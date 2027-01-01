//! The key that the workshop and Obeya know each other by, where `workshop
//! create` makes it anew and gives it to both.
//!
//! It is made anew where the file of Caddy's word has no mark that says it was
//! ([`names::mark_the_key`]), after Caddy has started with its files of now.
//! The new key goes into industry's secrets, the workshop starts with it, the
//! mark is written, and Obeya gets it. A run that ends before the mark leaves
//! the next one to make another key, and one that ends after it leaves the next
//! to give Obeya this one. So the mark does not wait for Obeya: one that is
//! stopped would else have a new key made, and everybody signed out, at each
//! run.
//!
//! Which key Obeya has started with is on record on the host, as its
//! container cannot be asked while it is stopped, and its file may be newer than
//! what runs. Every run that changes that file, `annex apply` too, says so on
//! the record first, and names the key there once Obeya was started with it.
//!
//! On a host without `names` no key is made anew, so nothing is given and
//! nothing said there, but where the record says that one was made
//! ([`ANEW`]) before the `names` were taken out.

use std::path::PathBuf;

use provision::create::{Runner, run_steps};
use provision::layout::Layout;
use provision::{MachineState as _, Service, Target};
use settings::Settings;
use settings::envfile::value_of;
use settings::view::annex::{ANNEX_OBEYA_KEY, OBEYA};
use settings::view::{Obeya, ObeyaNames, Sites};
use sha2::{Digest as _, Sha256};

use crate::annex::recipe;
use crate::machine::{self, in_root, root};
use crate::names;
use crate::service::{self, Fate};
use crate::workshop::{self, Keys, SECRETS, Stop};

const ON: Service = Service::Obeya;

/// What `doctor` says, and a run that could not give Obeya its key.
const EARLIER: &str = "Obeya still goes by its earlier key, so it and the workshop refuse each \
     other. This gives it the new one: sudo industry annex apply obeya";

/// The same where Obeya's file has the key, or none at all, and nothing says
/// what its process started with.
const NOT_KNOWN: &str = "Whether Obeya has started with the key that the workshop has is not known. \
     This starts it with that key: sudo industry annex apply obeya";

/// The same where no factory has Obeya and its process runs all the same.
const FOR_NOBODY: &str = "Obeya is on for no factory and still runs, without the key that the \
     workshop has. This turns it off: sudo industry annex apply obeya";

/// What a run adds to its last words where it made a key and ended before the
/// workshop was seen to start with it.
pub(crate) const ON_THE_WAY: &str = "Obeya's key was made anew in this run, and no run has gone \
     through with it yet: until one does, the workshop and Obeya may refuse each other. sudo \
     industry workshop create makes it whole";

/// Obeya's key in the secrets `tokens`.
pub(crate) fn of(tokens: &str) -> Option<String> {
    value_of(tokens, ANNEX_OBEYA_KEY)
}

/// Whether the workshop's file at `path` is the one of Obeya's key.
pub(crate) fn is_at(path: &str) -> bool {
    path.strip_prefix(SECRETS)
        .and_then(|name| name.strip_prefix('/'))
        == Some(ANNEX_OBEYA_KEY)
}

/// Whether the settings have a workshop and Obeya, and Obeya's container is
/// there, running or not.
pub(crate) fn is_there<R: Runner>(r: &R, s: &Settings) -> Result<bool, String> {
    if s.workshop.is_none() || !s.obeya_on() {
        return Ok(false);
    }
    r.machines()
        .exists(&Target::Service(ON))
        .map_err(|e| format!("whether Obeya's container is there could not be asked: {e}"))
}

/// Makes the key anew in industry's secrets, and returns what stands there
/// after it: a person may have set another in the same moment, and the last one
/// counts. `had` is the one of before. `on_the_way` is set as soon as the
/// secrets may have another.
pub(crate) fn make_anew(
    l: &Layout,
    keys: Keys<'_>,
    had: Option<&str>,
    on_the_way: &mut bool,
    say: &mut impl FnMut(&str),
) -> Result<String, Stop> {
    let had = had
        .ok_or_else(|| Stop::Settings(format!("{ANNEX_OBEYA_KEY} is not in industry's secrets")))?;
    let Some(renew) = keys.renew() else {
        say(&format!(
            "{ANNEX_OBEYA_KEY} is to be made anew, and this run cannot write where it reads \
             industry's secrets, so it stays as it is. This does it: sudo industry workshop create"
        ));
        return Ok(had.to_owned());
    };
    // Before the secrets have it: where this cannot be kept, the run ends
    // here, with nothing changed.
    write(l, ANEW).map_err(|e| {
        Stop::Failed(format!(
            "{ANNEX_OBEYA_KEY} is to be made anew, and the host cannot keep that it is, so it \
             stays as it is: {e}"
        ))
    })?;
    renew(ANNEX_OBEYA_KEY, say).map_err(Stop::Failed)?;
    *on_the_way = true;
    let now = of(&keys.read()?);
    match now {
        Some(now) if now != had && now.len() >= service::KEY_MIN && workshop::word(&now) => {
            say(&format!(
                "{ANNEX_OBEYA_KEY} is made anew in industry's secrets, whoever set the one of \
                 before. The workshop gets it now, and Obeya after it"
            ));
            Ok(now)
        }
        _ => Err(Stop::Failed(format!(
            "{ANNEX_OBEYA_KEY} was made anew, and industry's secrets do not have the new one: \
             another command may have written them in the same moment. Run sudo industry workshop \
             create again"
        ))),
    }
}

/// The words for a mark that was not written.
pub(crate) fn no_mark(why: String) -> String {
    format!(
        "the workshop goes by Obeya's new key, but that is not on record, so the next sudo \
         industry workshop create makes another: {why}"
    )
}

/// Where the host keeps which key Obeya started with: a sum of it, [`GIVING`]
/// or [`ANEW`].
fn record(l: &Layout) -> PathBuf {
    l.caddy_started().with_file_name("obeya-key")
}

/// The record from before Obeya's file changes until Obeya was started with it.
const GIVING: &str = "giving";

/// The record from before a key is made anew until Obeya was started with it,
/// whichever run does that.
const ANEW: &str = "anew";

fn sum(key: &str) -> String {
    format!("{:x}", Sha256::digest(format!("annex/{key}")))
}

fn write(l: &Layout, text: &str) -> Result<(), String> {
    let at = record(l);
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    files::write_atomic(&at, format!("{text}\n").as_bytes(), 0o600)
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// Keeps that Obeya started with `key`, or, where it does not run, that its
/// next start is with it.
pub(crate) fn keep(l: &Layout, key: &str) -> Result<(), String> {
    write(l, &sum(key))
}

/// Keeps that Obeya's files are about to change to those with `key`. Where its
/// file has that one and it has started with it, nothing of the key changes, and
/// the record says so.
pub(crate) fn giving<R: Runner>(r: &R, l: &Layout, key: &str) -> Result<(), String> {
    let its = machine::read(r, ON, OBEYA.key_file);
    match has(r, l, key) {
        Has::It if its.is_ok_and(|t| t.and_then(|t| of(&t)).as_deref() == Some(key)) => Ok(()),
        Has::ItUnrecorded => keep(l, key),
        _ => begin(l),
    }
}

/// [`GIVING`] on record, or [`ANEW`] still.
fn begin(l: &Layout) -> Result<(), String> {
    match kept(l).as_str() {
        ANEW => Ok(()),
        _ => write(l, GIVING),
    }
}

/// Whether `create` and `doctor` look at Obeya's key: on a host with `names`,
/// and where one was made anew that Obeya has not started with yet.
fn looks(l: &Layout) -> bool {
    names::has_key_mark(l).is_some() || kept(l) == ANEW
}

/// The record, empty where there is none.
fn kept(l: &Layout) -> String {
    let kept = std::fs::read_to_string(record(l)).unwrap_or_default();
    kept.trim_end().to_owned()
}

/// Which key Obeya has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Has {
    /// The one asked for, and it is on record.
    It,
    /// The one asked for, and it is not on record.
    ItUnrecorded,
    Another,
    /// Its process may have started with the one asked for or not.
    NotKnown,
    /// Its container does not run or does not answer, and nothing tells.
    Untold,
}

/// Obeya's file says what its next start is with, and what its process started
/// with only together with the record. Without a record that is an apply that
/// was done: its digest is written last and taken away first. A record of
/// another key, or of a run that was giving it one, says that the process may
/// be older than the file.
fn has<R: Runner>(r: &R, l: &Layout, key: &str) -> Has {
    let kept = kept(l);
    let Ok(text) = machine::read(r, ON, OBEYA.key_file) else {
        return match kept.as_str() {
            on_record if on_record == sum(key) => Has::It,
            "" | GIVING | ANEW => Has::Untold,
            _ => Has::Another,
        };
    };
    match text.as_deref().and_then(of) {
        None => return Has::NotKnown,
        Some(its) if its != key => return Has::Another,
        Some(_) if kept == sum(key) => return Has::It,
        Some(_) => {}
    }
    let Ok(rec) = recipe(&OBEYA) else {
        return Has::NotKnown;
    };
    // Asked after the file was read: what starts from here on has that key.
    let runs = service::process(&rec, r).map(|p| p.pid != 0);
    let applied = || matches!(machine::read(r, ON, &service::applied(&rec)), Ok(Some(_)));
    match runs {
        Some(false) => Has::ItUnrecorded,
        _ if !kept.is_empty() => Has::Another,
        _ if applied() => Has::ItUnrecorded,
        _ => Has::NotKnown,
    }
}

/// Whether a process of Obeya runs.
fn still_runs<R: Runner>(r: &R) -> bool {
    recipe(&OBEYA)
        .ok()
        .and_then(|rec| service::process(&rec, r))
        .is_some_and(|p| p.pid != 0)
}

/// Gives Obeya `key`, where it has another. One that runs is started again
/// with it, and only where it answers: a first start may take long and must
/// not begin anew. One that does not run gets the file and is not started. With
/// Obeya on for no factory nobody asks it, and `annex apply` gives it the key
/// when it is turned on, so a failure of that fails no run, and is said only
/// while its process still runs.
pub(crate) fn give<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    key: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if !looks(l) || !is_there(r, s)? {
        return Ok(());
    }
    let given = match has(r, l, key) {
        Has::It => return Ok(()),
        Has::ItUnrecorded => return keep(l, key),
        Has::NotKnown => put(r, l, s, key, NOT_KNOWN, say),
        Has::Another | Has::Untold => put(r, l, s, key, EARLIER, say),
    };
    if given.is_err() && Obeya::of(s).is_some_and(|o| o.factories.is_empty()) {
        if still_runs(r) {
            say(FOR_NOBODY);
        }
        return Ok(());
    }
    given
}

/// `words` are the last ones of a run that cannot.
fn put<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    key: &str,
    words: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let rec = recipe(&OBEYA)?;
    let left = |why: &str| format!("{why}. {words}");
    if !machine::holds(r, ON, &root(&["true"])?) {
        return Err(left("Obeya's container does not run, or does not answer"));
    }
    let ran = service::process(&rec, r)
        .ok_or_else(|| left("Obeya's container does not say whether Obeya runs"))?;
    let (bridge, _) = settings::bridge::bridge(s)?;
    let at: ObeyaNames = Sites::of(s, bridge)
        .obeya
        .ok_or("the settings have no [annex.obeya]")?;
    let ask = |retries| {
        let ask = service::answers_sh(at.address, at.port, retries);
        r.ask("sh", &["-c".to_owned(), ask]).is_ok_and(|o| o.ok())
    };
    if ran.pid != 0 && !ask(0) {
        return Err(format!(
            "Obeya does not answer yet, and is left to its start. Once it answers, do this. \
             {words}"
        ));
    }
    begin(l).map_err(|e| left(&e))?;
    let steps = [
        // It is of the files of before, and with it an apply of those would
        // find nothing to do.
        in_root(
            "Obeya: forget what the last apply wrote",
            ON,
            &["rm", "-f", "--", &service::applied(&rec)],
        )?,
        service::put_read(&rec, &service::key_put(&rec, key))?,
        in_root(
            "Obeya: start it again with its key, where it runs",
            ON,
            &argv_owners::systemd_argv("try-restart", &[], OBEYA.unit),
        )?,
    ];
    run_steps(r, &steps, say).map_err(|e| left(&e))?;
    if ran.pid == 0 {
        return keep(l, key);
    }
    let started = service::process(&rec, r);
    let answers = ask(service::ANSWER_RETRIES);
    let ended = || {
        format!(
            "Obeya has its new key and ended before it answered. See why with sudo incus \
             exec {} -- journalctl -u {}, then run sudo industry annex apply obeya",
            ON.name(),
            OBEYA.unit
        )
    };
    match service::fate(&rec, r, started) {
        _ if answers => {}
        Fate::Runs => say(
            "Obeya has its new key and is still starting. People see no Obeya yet; it opens by \
             itself as soon as it answers",
        ),
        Fate::Ended => {
            keep(l, key)?;
            return Err(ended());
        }
        Fate::Unknown => {
            return Err(left(
                "Obeya's container does not say whether Obeya started again",
            ));
        }
    }
    keep(l, key)?;
    say("Obeya has the key that the workshop has");
    Ok(())
}

/// What `doctor` says of the key, None where all is well, where the settings
/// have no Obeya, where a container of the two is not there or the workshop's
/// does not run, and on a host whose key is not looked at ([`looks`]).
/// `secrets` has industry's key for it, or why it cannot be read, which
/// `doctor` says for itself.
pub fn off<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    secrets: Result<Option<String>, String>,
) -> Option<String> {
    if !looks(l) || !is_there(r, s).unwrap_or(false) || !crate::workshop_runs(r) {
        return None;
    }
    if names::has_key_mark(l) == Some(false) {
        return Some(
            "Obeya's key is to be made new. This does it: sudo industry workshop create".to_owned(),
        );
    }
    let theirs = machine::read(
        r,
        Service::Workshop,
        &format!("{SECRETS}/{ANNEX_OBEYA_KEY}"),
    );
    let theirs = theirs.ok().flatten();
    let key = match (secrets.ok().flatten(), theirs) {
        (Some(ours), Some(theirs)) if ours != theirs => {
            return Some(
                "the workshop does not go by the key for Obeya that industry's secrets have. This \
                 gives it to the workshop and to Obeya: sudo industry workshop create"
                    .to_owned(),
            );
        }
        (ours, theirs) => ours.or(theirs)?,
    };
    let has = has(r, l, &key);
    if Obeya::of(s)?.factories.is_empty() {
        let well = matches!(has, Has::It | Has::ItUnrecorded);
        return (!well && still_runs(r)).then(|| FOR_NOBODY.to_owned());
    }
    match has {
        Has::It | Has::ItUnrecorded => None,
        Has::NotKnown => Some(NOT_KNOWN.to_owned()),
        Has::Another => Some(EARLIER.to_owned()),
        Has::Untold => Some(
            "Obeya's container does not run, or does not answer, so whether it has the key that \
             the workshop has is not known. This starts it and gives it the key: sudo industry \
             annex apply obeya"
                .to_owned(),
        ),
    }
}

/// A key that `init` has just made, on a host whose Caddy runs already with its
/// files of now: it is the first, so the mark is written at once.
/// Nothing is done where the workshop has a key still, or does not say, or
/// another run is at work: then the next `workshop create` makes another.
pub fn first<R: Runner>(r: &R, l: &Layout, s: &Settings, say: &mut impl FnMut(&str)) {
    if s.workshop.is_none() || names::has_key_mark(l) != Some(false) {
        return;
    }
    let Ok(_alone) = workshop::alone(l, "init") else {
        return;
    };
    let path = format!("{SECRETS}/{ANNEX_OBEYA_KEY}");
    let none = match workshop::has_container(r) {
        Ok(true) => matches!(machine::read(r, Service::Workshop, &path), Ok(None)),
        Ok(false) => true,
        Err(_) => false,
    };
    if none {
        // Refused where Caddy has yet to start with its files of now.
        let _ = names::mark_the_key(r, l, say);
    }
}
