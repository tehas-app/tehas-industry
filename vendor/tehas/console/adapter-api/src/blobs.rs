//! `blobs.read`, the host function by which an adapter reads the files the
//! write call in flight was given (docs/specs/2026-11-25-plugins-2.0.0-operator.md,
//! 10.2; `api/adapter/blobs.wit`). The shim gives a write call's files
//! (`CodeHostWrites::propose` and `upload`) for that call alone, each read
//! whole from the caller's `Blobs` and checked against its sum before the
//! adapter is entered: a call with a file not given whole is refused there,
//! so bytes that do not match never reach the adapter and it sends nothing
//! for them. Outside a write call given files, and for a sum the call was
//! not given, every read is `refused(invalid)`. The adapter host links it
//! beside `http`'s gate (#3339).

use std::io::Read;

use sha2::{Digest, Sha256};
use tehas_ports::{At, Blobs, Got, Outcome, Refusal, Sum};

use crate::bindings::tehas::adapter::blobs::Host;
use crate::bindings::tehas::adapter::outcome as w;
use crate::cross::{from, to};

/// What a read the call was not given answers, and a call given a file
/// not whole.
const INVALID: Outcome = Outcome::Refused(Refusal::Invalid);

/// The most bytes a given file may hold, 4 GiB: `blobs.read` takes its
/// offset as a u32, so it reaches no byte past this.
const MOST: u64 = 1 << 32;

/// The files of the write call in flight, by sum; none outside one.
#[derive(Debug, Default)]
pub struct Files {
    given: Option<Vec<(Sum, Vec<u8>)>>,
}

/// The port method an entry is a call of, by its name in the route table,
/// and the call's typed values by name (`Given::bounded`).
type Entered<'a> = Option<(&'a str, &'a dyn Fn(&str) -> Option<Vec<String>>)>;

/// The store's data of the call in flight: the shim gives its files there
/// for the call, and the adapter's `blobs` import reads them there; the
/// shim enters the call there too, with the time it must end by.
pub trait Given {
    /// The files of the write call in flight.
    fn files(&mut self) -> &mut Files;

    /// The call entering the adapter now must end by `end`: the earlier
    /// of the deadline it carries and the cap of a served call, the bound
    /// of the poll that caused it (10.9). The adapter's requests past it
    /// are answered unsent, as the gate holds each one to the deadline it
    /// opened with, and its run is cut there. `call` is the port method
    /// the entry is a call of, by its name in the route table
    /// (`tickets.what_is`), with the call's typed values by name: one
    /// value, none for a null, or every value of a list. None where the
    /// entry is no port method's call (a handle's making or release, a
    /// cite, the reports), so the gate begins the call of no route. The
    /// data that keeps no clock of its own (a test's) says nothing.
    fn bounded(&mut self, _end: At, _call: Entered<'_>) {}

    /// The credential export enters the adapter while the host has
    /// already armed the gate's call for it: every bound `bounded`
    /// gives, save the ending of the gate and the new begin, so the
    /// armed call of the credential ports lives from its arming to its
    /// answer and never stands for the next caller. The data that
    /// keeps no gate says nothing (tehas-app/tehas-factory#5533).
    fn bounded_export(&mut self, _end: At) {}

    /// The factory's own account id the entry brings, for the comment
    /// edit alone: the gate holds that call's comment write to an author
    /// the answer GitHub gave named a bot of this id. Called before every
    /// port call entry's `bounded`, with None for every entry but the
    /// edit, so a data that
    /// keeps no record of it, and a gate given none, refuse every
    /// comment write. The data that carries no gate says nothing.
    fn owner(&mut self, _bot: Option<std::num::NonZeroU64>) {}

    /// Whether the handle the entry comes on is a stranger's: opened as
    /// `Actor::Anonymous`, so every call of it begins with no credential
    /// and no writes. The shim knows the actor and says so here, as it
    /// says the bot's id, before every port call entry's `bounded`, true
    /// for a stranger's entry and false for every other. The data that
    /// keeps no gate says nothing.
    fn stranger(&mut self, _bare: bool) {}

    /// Whether the gate has made a request that left the host in the call
    /// now in flight, counted since the call entered. A late call that
    /// made one answers `sent maybe`, for a retry could send it again.
    /// The data that carries no gate says nothing.
    fn made_request(&self) -> bool {
        false
    }

    /// The merge-as of change `no` was answered done, and named what is
    /// not the branch it was to delete. The caller hears only `Unread`, so
    /// the host's log says which of the three it was. The data that keeps
    /// no log says nothing.
    fn misnamed(&mut self, _no: tehas_ports::ChangeNo, _why: &crate::cross::Misnamed) {}

    /// What the host read of the standing pair of the standing call in
    /// flight: the two rows of the standing read of the vetted entry,
    /// their answers of this call, and the id the caller itself gave as
    /// the argument, beside the login it asked under where the reading
    /// stands for a login of its own. None where the call armed no pair:
    /// the entry carries no such rows, which is a refusal in itself
    /// (tehas-app/tehas-factory#5243, tehas-app/tehas-factory#5587). The
    /// data that carries no gate says nothing.
    fn standing_read(
        &self,
        _asked: &str,
        _login: Option<&str>,
    ) -> Option<crate::shim::StandingRead> {
        None
    }

    /// The hosts a remote may name: the site's own hosts, and the hosts
    /// of the grant's origins. A remote is read with the site's own
    /// credential, so its URL is sent nowhere these hosts do not name.
    /// The data that carries no grant says none.
    fn remote_hosts(&self) -> Vec<String> {
        Vec::new()
    }

    /// The time the call in flight was armed to end by, as `bounded`
    /// left it: the earlier of the deadline the call carried and the cap
    /// of a served call. A call the epoch cut there answers the ports'
    /// timeout at or past it, whether the deadline was the caller's own
    /// or the cap. The data that keeps no clock of its own says nothing.
    fn ends_by(&self) -> Option<At> {
        None
    }
}

/// Whether `bytes` are the file `sum` names: its length and its sha-256.
fn matches(sum: &Sum, bytes: &[u8]) -> bool {
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    u64::try_from(bytes.len()).is_ok_and(|n| n == sum.len) && digest == sum.sha256.as_str()
}

/// The files `sums` name, each read whole from `files` and checked
/// against its sum, before the call that names them enters the adapter.
/// `Refused(Invalid)` when one is not given whole: a sum past `MOST`, one
/// the caller does not hold, or bytes that do not match it. No more than
/// the sum's length and one byte is read of any file, so a longer one is a
/// mismatch. A sum named twice is read once.
fn whole(sums: &[&Sum], files: &dyn Blobs) -> Got<Vec<(Sum, Vec<u8>)>> {
    let mut given: Vec<(Sum, Vec<u8>)> = Vec::new();
    for sum in sums {
        if given.iter().any(|(s, _)| s == *sum) {
            continue;
        }
        if sum.len > MOST {
            return Err(INVALID);
        }
        let reader = files.open(sum).ok_or(INVALID)?;
        let mut bytes = Vec::new();
        if reader.take(sum.len + 1).read_to_end(&mut bytes).is_err() || !matches(sum, &bytes) {
            return Err(INVALID);
        }
        given.push(((*sum).clone(), bytes));
    }
    Ok(given)
}

impl Files {
    /// The files of one write call: each of `sums`, read whole from
    /// `files` and checked against its sum (`whole`). `Refused(Invalid)`,
    /// and none given, when one is not given whole.
    pub(crate) fn give(&mut self, sums: &[&Sum], files: &dyn Blobs) -> Got<()> {
        self.given = None;
        self.given = Some(whole(sums, files)?);
        Ok(())
    }

    /// The write call is over: no file is given.
    pub(crate) fn end(&mut self) {
        self.given = None;
    }

    /// At most `len` bytes of the file `file` from byte `at`: none at or
    /// past its end. `Refused(Invalid)` outside a write call given files,
    /// and for a file the call was not given.
    pub fn piece(&self, file: &Sum, at: u32, len: u32) -> Got<Vec<u8>> {
        let bytes = self
            .given
            .as_ref()
            .and_then(|given| given.iter().find(|(s, _)| s == file))
            .map(|(_, bytes)| bytes)
            .ok_or(INVALID)?;
        let start = usize::try_from(at).map_or(bytes.len(), |a| a.min(bytes.len()));
        let end =
            usize::try_from(len).map_or(bytes.len(), |n| start.saturating_add(n).min(bytes.len()));
        Ok(bytes[start..end].to_vec())
    }
}

/// The adapter's `blobs` import. A sum that does not read is a file no
/// call was given.
impl Host for Files {
    fn read(&mut self, file: w::Sum, at: u32, len: u32) -> Result<Vec<u8>, w::Outcome> {
        let file = from::sum(file).map_err(|_| to::outcome(&INVALID))?;
        self.piece(&file, at, len).map_err(|o| to::outcome(&o))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    struct Held(Vec<(Sum, Vec<u8>)>);

    impl Blobs for Held {
        fn open(&self, sum: &Sum) -> Option<Box<dyn Read + '_>> {
            self.0
                .iter()
                .find(|(s, _)| s == sum)
                .map(|(_, b)| Box::new(&b[..]) as Box<dyn Read>)
        }
    }

    /// The sum of `bytes`.
    fn sum_of(bytes: &[u8]) -> Sum {
        let hex: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Sum {
            sha256: tehas_ports::Sha256::new(hex).unwrap(),
            len: bytes.len() as u64,
        }
    }

    #[test]
    fn a_given_file_is_read_in_pieces_and_none_past_its_end() {
        let bytes = b"2.0.0\n".to_vec();
        let sum = sum_of(&bytes);
        let mut files = Files::default();
        files
            .give(&[&sum], &Held(vec![(sum.clone(), bytes.clone())]))
            .unwrap();
        assert_eq!(files.piece(&sum, 0, 3), Ok(b"2.0".to_vec()));
        assert_eq!(files.piece(&sum, 3, 100), Ok(b".0\n".to_vec()));
        assert_eq!(files.piece(&sum, 6, 1), Ok(Vec::new()));
        assert_eq!(files.piece(&sum, u32::MAX, u32::MAX), Ok(Vec::new()));
        assert_eq!(
            Host::read(&mut files, to::sum(&sum), 0, u32::MAX),
            Ok(bytes)
        );
    }

    #[test]
    fn outside_a_write_call_and_for_a_file_not_given_a_read_is_refused() {
        let bytes = b"one".to_vec();
        let sum = sum_of(&bytes);
        let held = Held(vec![(sum.clone(), bytes)]);
        let mut files = Files::default();
        let refused = Err(INVALID);
        assert_eq!(files.piece(&sum, 0, 3), refused);
        files.give(&[], &held).unwrap();
        assert_eq!(files.piece(&sum, 0, 3), refused, "a call given no file");
        files.give(&[&sum], &held).unwrap();
        assert!(files.piece(&sum, 0, 3).is_ok());
        files.end();
        assert_eq!(files.piece(&sum, 0, 3), refused, "after the call");
        let mut bad = to::sum(&sum);
        bad.len = "x".into();
        assert_eq!(
            Host::read(&mut files, bad, 0, 3),
            Err(to::outcome(&INVALID))
        );
    }

    #[test]
    fn bytes_that_do_not_match_their_sum_are_never_given() {
        let bytes = b"one".to_vec();
        let sum = sum_of(&bytes);
        let mut longer = sum.clone();
        longer.len += 1;
        let mut other = sum.clone();
        other.sha256 = tehas_ports::Sha256::new("0".repeat(64)).unwrap();
        let held = Held(vec![
            (longer.clone(), bytes.clone()),
            (other.clone(), bytes.clone()),
        ]);
        for s in [&longer, &other, &sum] {
            assert_eq!(whole(&[s], &held).map(drop), Err(INVALID), "{s:?}");
        }
        let good = Held(vec![(sum.clone(), bytes.clone()), (other.clone(), bytes)]);
        assert!(whole(&[&sum, &sum], &good).is_ok(), "a sum named twice");
        assert_eq!(
            whole(&[&sum, &other], &good).map(drop),
            Err(INVALID),
            "one file not whole refuses the call"
        );
    }
}
