//! What a person is told of a factory's reads: a line says what is wrong and
//! has one next step, which is a command of industry's or a deed on the host.
//! A factory's own words stand in quotes and are called its words.

use std::path::Path;

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use factory_read::{
    Command, Fault, NotTaken, PlaceFault, PortWord, ProbeFault, Record, RecordError, Unasked,
    UnlistedWord, are_folders_sound,
};

/// The most of a factory's words that one line has.
const MOST: usize = 300;

/// Before the one next step of a line.
pub(super) const NEXT: &str = "Next: ";

/// Said where the host has no mark: nothing asks a factory for keys then.
pub const NO_MARK: &str = "this host has no id of its own in /etc/machine-id, by which the keys \
     that it makes are told from another host's. Next: sudo systemd-machine-id-setup";

/// Said where a factory is read by MCP again: industry stops no read server.
pub(super) fn server_goes_on(whose: &str) -> String {
    let unit = [factory_read::UNIT];
    let off = argv_owners::systemd_user_argv("disable", &["--now"], &unit).join(" ");
    format!(
        "{whose}, where one runs, goes on. To stop it, as the factory's user in its machine: {off}"
    )
}

/// `words`, which a factory wrote, as [`bounded::quoted`] shows them: no more than
/// [`MOST`] of them, and with no secret's shape in them.
pub(super) fn quoted(words: &str) -> String {
    let masked = redact::mask(words.trim());
    let mut shown: String = masked.chars().take(MOST).collect();
    if masked.chars().nth(MOST).is_some() {
        shown.push_str("...");
    }
    bounded::quoted(&shown)
}

/// `at` as a person reads it, in UTC.
pub(super) fn time(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// How long `span` is, to the minute.
pub(super) fn long(span: TimeDelta) -> String {
    let (days, hours, minutes) = (span.num_days(), span.num_hours() % 24, span.num_minutes());
    let of = |n: i64, word: &str| match n {
        1 => format!("1 {word}"),
        n => format!("{n} {word}s"),
    };
    match (days, hours) {
        (0, 0) => of(minutes, "minute"),
        (0, hours) => format!("{} and {}", of(hours, "hour"), of(minutes % 60, "minute")),
        (days, hours) => format!("{} and {}", of(days, "day"), of(hours, "hour")),
    }
}

/// What makes the install of `factory` anew: its machine is held to one address
/// and its settings have what this release sets.
pub(super) fn anew(factory: &str) -> String {
    format!(
        "sudo industry factory drain {factory}, sudo industry factory create {factory}, then sudo \
         industry factory undrain {factory}"
    )
}

/// The steps of the read interface's specification for a factory whose state may be
/// an old one: restored, copied, or back from a release without the interface. Keys that
/// were removed work there again, so each key goes and the certificate is another,
/// before its read server runs. They are a person's, as `user` in its machine; industry
/// takes none of them.
pub(super) fn steps_of_old(factory: &str, user: &str) -> String {
    let unit = [factory_read::UNIT];
    let off = argv_owners::systemd_user_argv("disable", &["--now"], &unit).join(" ");
    format!(
        "as {user} in the machine of {factory}: {off}; tehas read-key remove --all; tehas read-cert \
         make --replace; tehas read-cert switch --to with the pin that this gave; tehas read confirm"
    )
}

/// The step out of a read server that runs and does not answer: `enable --now` starts no
/// unit that is active. `then` is the command that goes on.
pub(super) fn restart(then: Option<&str>) -> String {
    let unit = [factory_read::UNIT];
    let argv = argv_owners::systemd_user_argv("restart", &[], &unit).join(" ");
    let then = then.map_or(String::new(), |then| format!("; then {then}"));
    format!(
        "{THERE}: {argv}, and where that does not help, look at journalctl --user -u {}{then}",
        factory_read::UNIT
    )
}

/// One line on `factory`: what is wrong, and the step out of it.
pub(super) fn line(factory: &str, wrong: &str, next: &str) -> String {
    format!("factory {factory}: {wrong}. {NEXT}{next}")
}

/// The step of what the hourly pass does by itself.
const WAITS: &str = "none now, the next hourly pass looks again";

/// The line on keys of this host's that the record of `factory` does not name and that
/// may be good there: the word on the disk says so, whatever stops who asks from asking
/// the factory, or the record was lost or does not read, so that it names none of the keys
/// it had. None where one of the faults `shown` tells of such a key already, and once
/// each of them has ended by itself.
pub(super) fn keys_left(records: &Path, factory: &str, shown: &[Fault]) -> Option<String> {
    let now = Utc::now();
    let record = Record::read(records, factory, now);
    let is_unread = !matches!(record, Ok(_) | Err(RecordError::Shared { .. }));
    let has_word = Record::has_first_step(records, factory)
        && !Record::has_outlived_keys(records, factory, now);
    let is_left = (is_unread || has_word) && !shown.iter().any(Fault::is_of_a_key_left);
    let what = "a key to its read port that no reader of this host uses may be good there still";
    let next = match is_unread {
        true => "mend its record first, then the next hourly pass looks for the key",
        false => WAITS,
    };
    is_left.then(|| line(factory, what, next))
}

/// `lines`, each once: one cause can stop the key of each reader alike.
pub(super) fn once(lines: Vec<String>) -> Vec<String> {
    let mut all: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        if !all.contains(&line) {
            all.push(line);
        }
    }
    all
}

/// Who is told of a fault, by which its step goes: "the same command again" is a step
/// for a person at that command alone, and the hourly pass is one only for what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    /// The hourly pass, and the doctor after it.
    Pass,
    /// The pass over the keys that a step left at a factory which is read by MCP.
    LeftOver,
    /// `industry read on`. No pass leads a factory to HTTPS, and the other commands are
    /// for one that is there.
    On,
    /// `industry read first`, which writes a record that says MCP.
    First,
    Learn,
    Keys,
    Confirm,
    /// `industry read confirm` of a factory that is read by MCP and stood. It confirms
    /// and starts that one, and starts no other.
    ConfirmMcp,
}

impl By {
    /// Whether the factory is read by MCP and `read on` is what leads on.
    fn is_mcp(self) -> bool {
        matches!(self, By::On | By::First | By::ConfirmMcp)
    }

    /// The command that the person typed.
    fn command(self, factory: &str) -> Option<String> {
        let own = |what: &str| Some(format!("sudo industry read {what} {factory}"));
        match self {
            By::Pass | By::LeftOver => None,
            By::On => own("on"),
            By::First => own("first"),
            By::Learn => own("learn"),
            By::Keys => own("keys"),
            By::Confirm | By::ConfirmMcp => Some("sudo industry read confirm".to_owned()),
        }
    }

    /// The step where nothing is wrong that a person mends. What a person asked for is
    /// done by the same command alone: no pass learns a certificate, confirms or starts a
    /// server, makes keys that are not due or leads a factory to HTTPS.
    pub(super) fn waits_for(self, factory: &str) -> String {
        self.command(factory).unwrap_or_else(|| WAITS.to_owned())
    }
}

/// One line on `fault` of `factory`, whose record is in the folder `records`, for who
/// is told `by`.
pub(super) fn told(records: &Path, factory: &str, fault: &Fault, by: By) -> String {
    let step = step(records, factory, fault, by);
    line(factory, &fault.to_string(), &step)
}

/// The step of [`told`].
pub(super) fn step(records: &Path, factory: &str, fault: &Fault, by: By) -> String {
    let step = next(records, factory, fault, by);
    match by {
        By::On if *fault != Fault::NotMcp => then_on(factory, &step),
        By::First | By::ConfirmMcp => for_mcp(factory, &step),
        _ => step,
    }
}

/// `step` for a factory that is read by MCP. `read keys` and `read learn` are for one
/// over HTTPS and refuse it, and `read on` does the work of both.
fn for_mcp(factory: &str, step: &str) -> String {
    let own = |what: &str| format!("sudo industry read {what} {factory}");
    step.replace(&own("learn"), &own("on"))
        .replace(&own("keys"), &own("on"))
}

/// `step` for a factory that `read on` leaves on MCP: only the same command again leads
/// it to HTTPS.
pub(super) fn then_on(factory: &str, step: &str) -> String {
    let (on, step) = (
        format!("sudo industry read on {factory}"),
        for_mcp(factory, step),
    );
    match step.contains(&on) || step.contains("the same command again") {
        true => step,
        false => format!("{step}, then {on}"),
    }
}

/// Whether `fault` may pass by itself, so that no person has to act on it yet: a
/// factory that is silent or slow, another command at work, a container that is down.
pub(super) fn may_pass(fault: &Fault) -> bool {
    match fault {
        Fault::Unasked(why) | Fault::KeyMayStay(_, why) => why.may_pass(),
        Fault::Record(RecordError::Busy)
        | Fault::StrangePin {
            place: factory_read::Place::Next,
            ..
        }
        | Fault::PortShut(PortWord::Clock)
        | Fault::Probe(
            ProbeFault::Declined(_)
            | ProbeFault::Busy
            | ProbeFault::Slow
            | ProbeFault::TooLarge
            | ProbeFault::NotUnderstood,
        )
        | Fault::KeyFile(_, PlaceFault::Failed | PlaceFault::Slow)
        | Fault::KeyNotRemoved(_)
        | Fault::Contradicts
        | Fault::Changed
        | Fault::TooLong => true,
        Fault::Record(_)
        | Fault::NotHttps
        | Fault::NotMcp
        | Fault::ClocksApart(_)
        | Fault::NoCertificate
        | Fault::StrangePin { .. }
        | Fault::OthersPin { .. }
        | Fault::PortShut(_)
        | Fault::Probe(_)
        | Fault::CertNotTaken(_)
        | Fault::KeyNotTaken(..)
        | Fault::KeyGone(_)
        | Fault::KeyUnknown(_)
        | Fault::KeyEnd(_)
        | Fault::StoreClosed(_)
        | Fault::Unlisted(_)
        | Fault::CertWaits(_)
        | Fault::CertBroken
        | Fault::KeyFile(..) => false,
    }
}

/// Whether no step is needed for `fault`, now or later.
pub(super) fn needs_nothing(fault: &Fault) -> bool {
    let next = factory_read::Place::Next;
    matches!(fault, Fault::StrangePin { place, .. } if *place == next)
}

/// Behind a deed that has to be done before a command that a person typed.
const AGAIN: &str = ", then the same command again";

/// The step that makes the folder of the records and that of `factory` such that a
/// record can be changed there. The record stays where it is.
fn closed_again(records: &Path, factory: &str) -> String {
    format!(
        "make {} and {} folders of root's own that nobody else can write in{AGAIN}",
        records.display(),
        Record::folder(records, factory).display()
    )
}

/// The step out of what is wrong with a record.
pub(super) fn of_record(records: &Path, factory: &str, fault: &RecordError) -> String {
    let own = |what: &str| format!("sudo industry read {what} {factory}");
    match fault {
        // It is the folder's fault and not the record's.
        RecordError::Unreadable | RecordError::Open | RecordError::NotOurs
            if !are_folders_sound(records, factory) =>
        {
            closed_again(records, factory)
        }
        RecordError::Missing => own("first"),
        RecordError::Unreadable
        | RecordError::Open
        | RecordError::NotOurs
        | RecordError::Damaged(_)
        | RecordError::Mixed(_) => format!(
            "move {} to another folder, then {}",
            Record::file(records, factory).display(),
            own("first")
        ),
        RecordError::Shared { what, .. } if what.contains("key") => own("keys"),
        RecordError::Shared { .. } => own("learn"),
        RecordError::Busy => "the same command again in some minutes".to_owned(),
        RecordError::NotWritten => {
            format!("look whether the host's disk is full{AGAIN}")
        }
        RecordError::Stands | RecordError::Unchanged => "none is needed".to_owned(),
    }
}

/// Where the factory's own commands are typed.
pub(super) const THERE: &str = "as the factory's user in its machine";

/// What a person does where the certificate is not what is wrong.
const OF_MAKE: &str = "Where read-cert make ends with 1, put only that right: its disk is full, or \
     its user has no rights in the read interface's folder";

/// The removal of every key of a factory, which alone mends its store of them.
pub(super) const ALL_OUT: &str = "as the factory's user in its machine: tehas read-key remove \
     --all, and run it again until it ends with 0";
/// What a person knows before they type [`ALL_OUT`].
pub(super) const OF_ALL_OUT: &str = "Every key there ends by that, another host's too, and where it ends with 1, make room on \
     its disk first, or give its user the rights in the read interface's folder back";

/// The one order of steps where a factory's store of keys is closed, lost or broken: until
/// each key is out nothing else goes on there, and its read server ends when it is
/// started. No copy of its log or of the store is ever put back: a key that was removed
/// since could open again.
fn keys_anew(factory: &str, by: By) -> String {
    let then = match by {
        By::LeftOver => String::new(),
        By::On | By::First => format!("; then sudo industry read on {factory}"),
        By::ConfirmMcp => {
            format!("; then sudo industry read confirm, then sudo industry read on {factory}")
        }
        By::Pass | By::Learn | By::Keys | By::Confirm => format!(
            "; then sudo industry read confirm, where its read server has ended; then sudo \
             industry read keys {factory}"
        ),
    };
    format!("{ALL_OUT}{then}. {OF_ALL_OUT}")
}

/// Another certificate in the place of the one that is served, and the command that takes
/// it. The factory renews none by itself, and one that ended cannot be read with.
fn cert_anew(factory: &str, by: By) -> String {
    let on = match by.is_mcp() {
        true => format!("sudo industry read on {factory}"),
        false => {
            format!("sudo industry read learn {factory}, then sudo industry read keys {factory}")
        }
    };
    format!(
        "{THERE}: tehas read-cert make, then tehas read-cert switch --to with the pin that this \
         gave; then {on}. {OF_MAKE}"
    )
}

/// The step out of a command of the factory's that gave no answer.
fn of_unasked(factory: &str, why: Unasked, by: By) -> String {
    let again = by.command(factory);
    let then = |step: String| match &again {
        Some(again) => format!("{step}, then {again}"),
        None => step,
    };
    let look = |what: &str| then(format!("{THERE}: {what}"));
    match why {
        Unasked::Off(_) => then(format!(
            "sudo industry factory start {factory}, where its machine does not run"
        )),
        Unasked::NotRun => {
            then("look whether Incus answers on this host: sudo incus list".to_owned())
        }
        Unasked::Busy => match &again {
            Some(again) => format!("the same command again in a moment: {again}"),
            None => by.waits_for(factory),
        },
        Unasked::Slow | Unasked::Ended(None | Some(255)) => by.waits_for(factory),
        Unasked::Unset => look(
            "tehas read-cert show, which names the setting or the home that is not there; put \
             that right",
        ),
        why if why.is_unknown_there() => then(format!(
            "sudo industry factory upgrade {factory}, to a release that has the read interface"
        )),
        Unasked::Refused(Command::KeyList) => keys_anew(factory, by),
        Unasked::Refused(Command::CertShow) => cert_anew(factory, by),
        Unasked::Refused(_) | Unasked::Ended(_) | Unasked::TooLarge | Unasked::NotUnderstood => {
            look(
                "tehas read-cert show and tehas read-key list, which say what is wrong there, and df \
             -h, as its disk may be full",
            )
        }
    }
}

/// The one step out of `fault`. It is industry's own, or a deed on a machine:
/// what a factory itself names as a step is never repeated.
fn next(records: &Path, factory: &str, fault: &Fault, by: By) -> String {
    let own = |what: &str| format!("sudo industry read {what} {factory}");
    // `read confirm` starts no server of a factory that is read by MCP, but of one that
    // stood.
    let opens = || match by {
        By::On => own("on"),
        _ => "sudo industry read confirm".to_owned(),
    };
    let manual = |what: &str| format!("what the factory's manual says of {what}");
    match fault {
        // There is no command to type again.
        Fault::Record(RecordError::Busy) if by.command(factory).is_none() => WAITS.to_owned(),
        Fault::Record(e) => {
            let step = of_record(records, factory, e);
            match by.command(factory) {
                Some(_) => step,
                // Nor here: the pass comes again by itself.
                None => step.replace(AGAIN, ""),
            }
        }
        Fault::NotHttps => own("on"),
        Fault::NotMcp => "none is needed".to_owned(),
        Fault::Unasked(why) => of_unasked(factory, *why, by),
        Fault::ClocksApart(_) => {
            format!("set the clock that is wrong, this host's or that of {factory}'s machine")
        }
        Fault::NoCertificate | Fault::Probe(ProbeFault::Shut) => {
            format!("{}, which starts its read server after your yes", opens())
        }
        Fault::StrangePin {
            place: factory_read::Place::Current,
            ..
        } => own("learn"),
        Fault::StrangePin { .. } => {
            "none is needed, its readers read on and a renewal takes it when one is due".to_owned()
        }
        Fault::OthersPin { .. } => format!("{}, then {}", manual("a copied machine"), own("learn")),
        Fault::PortShut(PortWord::Clock) => {
            format!("set the clock of {factory}'s machine")
        }
        Fault::PortShut(PortWord::Old | PortWord::Ahead | PortWord::Missing) => {
            "sudo industry read confirm".to_owned()
        }
        Fault::PortShut(_) => manual("a read port that stays shut"),
        Fault::Probe(why) => of_probe(factory, why, by),
        // The clocks were compared just before, and agree.
        Fault::CertNotTaken(NotTaken::EndsSoon | NotTaken::TooLong) => cert_anew(factory, by),
        Fault::KeyNotTaken(..) => format!("set the clock of {factory}'s machine"),
        Fault::KeyGone(_) => format!("{}, once you know who removed it", own("keys")),
        Fault::KeyUnknown(_) | Fault::KeyEnd(_) => own("keys"),
        Fault::KeyFile(_, PlaceFault::Missing | PlaceFault::Open | PlaceFault::Damaged) => {
            own("keys")
        }
        Fault::KeyFile(..) => "sudo industry workshop create".to_owned(),
        Fault::StoreClosed(_) => keys_anew(factory, by),
        // The keys that it lists are good, and go on working.
        Fault::Unlisted(UnlistedWord::ListShort) => format!(
            "{THERE}: tehas read-key list, which names each such key, and tehas read-key remove \
             with the id of each; then {}",
            opens()
        ),
        Fault::Unlisted(UnlistedWord::ListLost) => keys_anew(factory, by),
        // A word of a later release of the factory's.
        Fault::Unlisted(_) => format!(
            "sudo industry upgrade, to a release that knows what the factory says; then {}",
            opens()
        ),
        Fault::CertBroken => format!(
            "{THERE}: tehas read-cert make --replace; then {}. {OF_MAKE}",
            opens()
        ),
        Fault::CertWaits(pin) => format!(
            "{THERE}: tehas read-cert switch --to {}; then {}",
            pin.as_str(),
            opens()
        ),
        // Whoever clears the factory again asks for that key too: the pass each hour, and
        // `read on`. No new key is wanted for it.
        Fault::KeyMayStay(_, why) if why.may_pass() && !matches!(why, Unasked::Off(_)) => {
            match by {
                By::On => own("on"),
                _ => WAITS.to_owned(),
            }
        }
        Fault::KeyMayStay(_, why) => of_unasked(factory, *why, by),
        Fault::KeyNotRemoved(_) | Fault::Contradicts | Fault::TooLong => by.waits_for(factory),
        Fault::Changed => match by.command(factory) {
            Some(_) => "the same command again, which shows what it is now".to_owned(),
            None => WAITS.to_owned(),
        },
    }
}

/// The step at a server that may answer the next time, and what mends one that does not.
fn lasts(factory: &str, by: By) -> String {
    format!(
        "{}. Where it lasts, {}",
        by.waits_for(factory),
        restart(by.command(factory).as_deref())
    )
}

/// The step out of a read that was not good, but for a port that is shut.
fn of_probe(factory: &str, why: &ProbeFault, by: By) -> String {
    let own = |what: &str| format!("sudo industry read {what} {factory}");
    match why {
        ProbeFault::WrongPin { .. } => format!(
            "find out who answers at the address of {factory}'s machine; nothing is read and no \
             key is sent until its own certificate is shown there"
        ),
        ProbeFault::Ended => cert_anew(factory, by),
        ProbeFault::NoKeys => keys_anew(factory, by),
        ProbeFault::Cut => restart(by.command(factory).as_deref()),
        // One that never answers well looks the same at each read, and nothing here counts
        // them. These two commands read with a key made just now, so another new one does
        // not help either.
        ProbeFault::KeyRefused(_) | ProbeFault::Unusable if matches!(by, By::Keys | By::On) => {
            lasts(factory, by)
        }
        ProbeFault::KeyRefused(_) | ProbeFault::Unusable => own("keys"),
        ProbeFault::Slow
        | ProbeFault::Declined(_)
        | ProbeFault::Busy
        | ProbeFault::TooLarge
        | ProbeFault::NotUnderstood => lasts(factory, by),
        ProbeFault::OtherFactory => format!(
            "hold TEHAS_REPO in factories/{factory}/instance.env of the settings against the \
             repository that the factory works on"
        ),
        ProbeFault::Shut => by.waits_for(factory),
    }
}

#[cfg(test)]
mod tests {
    use factory_read::{CertPin, ClosedWord, Place, Reader, Unasked};

    use super::*;

    #[test]
    fn a_factorys_words_stay_in_their_quotes_on_one_line() {
        for (words, want) in [
            ("the port is taken", "\"the port is taken\""),
            ("a \"b\" \u{201d}c\\", "\"a 'b' 'c\\\\\""),
            (
                "x\nNext: sudo sh\u{1b}[2J",
                "\"x\\nNext: sudo sh\\u{1b}[2J\"",
            ),
            ("a\u{202e}b", "\"a\\u{202e}b\""),
        ] {
            assert_eq!(quoted(words), want);
        }
        let long = quoted(&"a".repeat(MOST + 1));
        assert_eq!(long.len(), MOST + 5, "{long}");
        let secret = "ghp_a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2";
        assert!(!quoted(&format!("key {secret}")).contains(secret));
    }

    #[test]
    fn a_span_is_said_in_two_words() {
        for (minutes, want) in [
            (1, "1 minute"),
            (61, "1 hour and 1 minute"),
            (3 * 24 * 60 + 125, "3 days and 2 hours"),
        ] {
            assert_eq!(long(TimeDelta::minutes(minutes)), want);
        }
    }

    /// The keys go before the certificate, and the confirm is the last.
    #[test]
    fn the_steps_of_an_old_state_are_in_the_specifications_order() {
        let said = steps_of_old("acme", "tehas");
        let order = [
            "disable --now tehas-read.service",
            "read-key remove --all",
            "read-cert make --replace",
            "read-cert switch --to",
            "read confirm",
        ];
        let at: Vec<_> = order.iter().map(|step| said.find(step).unwrap()).collect();
        assert!(at.is_sorted() && !said.contains("sudo industry"), "{said}");
    }

    /// The table of exits: what each means, whether it may pass, and the step, for the
    /// hourly pass and for a person at `read keys`.
    #[test]
    fn each_exit_has_its_meaning_and_its_step() {
        let there = "as the factory's user in its machine: ";
        let own = |step: &str| format!("{there}{step}");
        let look = own("tehas read-cert show and tehas read-key list, which say what is wrong");
        let out = own(
            "tehas read-key remove --all, and run it again until it ends with 0; then \
                       sudo industry read confirm, where its read server has ended; then sudo \
                       industry read keys acme",
        );
        let made = own(
            "tehas read-cert make, then tehas read-cert switch --to with the pin that \
                        this gave; then sudo industry read learn acme, then sudo industry read \
                        keys acme",
        );
        let waits = "none now, the next hourly pass looks again";
        let keys = "sudo industry read keys acme";
        let start = "sudo industry factory start acme, where its machine does not run";
        for (why, meaning, passes, pass, person) in [
            (
                Unasked::Busy,
                "ended with 75, as another command",
                true,
                waits,
                "the same command again in a moment: sudo industry read keys acme",
            ),
            (
                Unasked::Off(1),
                "ended with 1, and its machine gives no",
                true,
                start,
                start,
            ),
            (
                Unasked::Off(255),
                "ended with 255, and its machine",
                true,
                start,
                start,
            ),
            (
                Unasked::Unset,
                "ended with 78, as a setting or",
                false,
                &own("tehas read-cert show, which names the setting"),
                &own("tehas read-cert show, which names the setting"),
            ),
            (
                Unasked::Refused(Command::CertShow),
                "read-cert show ended with 1: its certificate",
                false,
                &made,
                &made,
            ),
            (
                Unasked::Refused(Command::KeyList),
                "read-key list ended with 1: its list of keys",
                false,
                &out,
                &out,
            ),
            (
                Unasked::Refused(Command::Confirm),
                "read confirm ended with 1: it refused",
                false,
                &look,
                &look,
            ),
            (
                Unasked::Refused(Command::KeyRemove),
                "read-key remove ended with 1",
                false,
                &look,
                &look,
            ),
            (
                Unasked::Ended(Some(64)),
                "ended with 64, as its release does not",
                false,
                "sudo industry factory upgrade acme",
                "sudo industry factory upgrade acme",
            ),
            (Unasked::Ended(Some(2)), "ended with 2", false, &look, &look),
            (
                Unasked::Ended(None),
                "was ended by a signal",
                true,
                waits,
                keys,
            ),
            (Unasked::Slow, "took too long", true, waits, keys),
            (
                Unasked::NotRun,
                "could not be run",
                true,
                "look whether Incus answers",
                "look whether Incus answers",
            ),
            (
                Unasked::NotUnderstood,
                "printed what was not understood",
                false,
                &look,
                &look,
            ),
        ] {
            let fault = Fault::Unasked(why);
            assert_eq!(may_pass(&fault), passes, "{why:?}");
            for (by, step) in [(By::Pass, pass), (By::Keys, person)] {
                let said = told(Path::new("/r"), "acme", &fault, by);
                let (wrong, next) = said.split_once(NEXT).unwrap();
                assert!(
                    wrong.contains(&format!("the factory's command {meaning}")),
                    "{said}"
                );
                assert!(next.starts_with(step), "{by:?}: {said}");
                let is_off = matches!(why, Unasked::Off(_));
                assert_eq!(said.contains("factory start"), is_off, "{by:?}: {said}");
                assert!(
                    !said.contains('\n') && said.matches(NEXT).count() == 1,
                    "{said}"
                );
                // A key that may be left there goes by the same cause.
                let stays = Fault::KeyMayStay(Reader::Watch, why);
                let left = told(Path::new("/r"), "acme", &stays, by);
                assert_eq!(left.contains("factory start"), is_off, "{by:?}: {left}");
                assert_eq!(may_pass(&stays), passes, "{left}");
                // Nothing that wants a person is told as what passes.
                assert!(passes || !said.contains("none now"), "{said}");
            }
        }
    }

    /// Whoever takes every key out is told before whose they are, and what to do where that
    /// does not go through, wherever the step stands.
    #[test]
    fn the_removal_of_all_keys_says_whose_they_are_and_what_it_needs() {
        let closed = Fault::StoreClosed(ClosedWord::LogLost);
        let (confirm, on) = (
            "; then sudo industry read confirm",
            "sudo industry read on acme. ",
        );
        let keys = "; then sudo industry read keys acme. ";
        for (by, then) in [
            (By::Pass, [confirm, keys]),
            (By::LeftOver, ["", ". Every key"]),
            (By::On, ["; then ", on]),
            (By::First, ["; then ", on]),
            (By::Learn, [confirm, keys]),
            (By::Keys, [confirm, keys]),
            (By::Confirm, [confirm, keys]),
            // A confirm opens the port of one of MCP, and leads it no further.
            (By::ConfirmMcp, [confirm, on]),
        ] {
            let said = told(Path::new("/r"), "acme", &closed, by);
            let (_, after) = said.split_once(ALL_OUT).expect(&said);
            assert!(after.starts_with(then[0]), "{by:?}: {said}");
            assert!(after.contains(then[1]), "{by:?}: {said}");
            assert!(said.ends_with(&format!(". {OF_ALL_OUT}")), "{by:?}: {said}");
        }
        for word in ["another host's too", "ends with 1, make room"] {
            assert!(OF_ALL_OUT.contains(word));
        }
    }

    /// A `read on` that failed names itself again for each fault, and never a command
    /// that refuses a factory of MCP.
    #[test]
    fn a_first_step_that_failed_names_itself_again() {
        let pin = CertPin::new(&"0a".repeat(32)).unwrap();
        for fault in [
            Fault::Unasked(Unasked::Off(1)),
            Fault::Unasked(Unasked::Busy),
            Fault::Unasked(Unasked::Slow),
            Fault::Unasked(Unasked::Refused(Command::CertShow)),
            Fault::Unasked(Unasked::Refused(Command::KeyList)),
            Fault::Unasked(Unasked::Refused(Command::KeyMake)),
            Fault::Probe(ProbeFault::Slow),
            Fault::Probe(ProbeFault::Busy),
            Fault::Probe(ProbeFault::Shut),
            Fault::Probe(ProbeFault::Cut),
            Fault::Probe(ProbeFault::NoKeys),
            Fault::Probe(ProbeFault::KeyRefused(401)),
            Fault::Probe(ProbeFault::Ended),
            Fault::PortShut(PortWord::Old),
            Fault::PortShut(PortWord::Clock),
            Fault::StoreClosed(ClosedWord::LogLost),
            Fault::CertWaits(pin),
            Fault::CertBroken,
            Fault::KeyNotRemoved(Reader::Watch),
            Fault::NoCertificate,
            Fault::TooLong,
        ] {
            let said = told(Path::new("/r"), "acme", &fault, By::On);
            assert!(said.contains("sudo industry read on acme"), "{said}");
            for not in ["read keys", "read learn", "hourly pass"] {
                assert!(!said.contains(not), "{said}");
            }
        }
    }

    /// Another `read on` was first: there is nothing to do, and not the same command again.
    #[test]
    fn a_first_step_that_somebody_else_took_wants_none() {
        let said = told(Path::new("/r"), "acme", &Fault::NotMcp, By::On);
        assert!(said.ends_with("Next: none is needed"), "{said}");
    }

    /// Each fault told to each who is told: one line with one step that the mask leaves as
    /// it is. That the pass looks again is said to nobody but the pass, but for the work
    /// that is its own whoever asked, and never of what a person mends.
    #[test]
    fn a_line_names_a_step_or_what_the_pass_does_by_itself() {
        use Command as C;
        let pin = CertPin::new(&"0a".repeat(32)).unwrap();
        let mut why = vec![
            Unasked::NotRun,
            Unasked::Off(1),
            Unasked::Off(255),
            Unasked::Busy,
            Unasked::Unset,
            Unasked::Slow,
            Unasked::TooLarge,
            Unasked::NotUnderstood,
        ];
        why.extend([None, Some(2), Some(64), Some(255)].map(Unasked::Ended));
        let commands = [
            C::CertShow,
            C::CertMake,
            C::CertSwitch,
            C::KeyList,
            C::KeyMake,
        ];
        why.extend(commands.map(Unasked::Refused));
        why.extend([C::KeyRemove, C::Confirm].map(Unasked::Refused));
        let mut faults: Vec<Fault> = why.iter().map(|w| Fault::Unasked(*w)).collect();
        faults.extend(why.iter().map(|w| Fault::KeyMayStay(Reader::Watch, *w)));
        let probes = [
            ProbeFault::Shut,
            ProbeFault::Cut,
            ProbeFault::WrongPin { seen: None },
            ProbeFault::Ended,
            ProbeFault::KeyRefused(401),
            ProbeFault::NoKeys,
            ProbeFault::Declined(500),
            ProbeFault::Busy,
            ProbeFault::Slow,
            ProbeFault::TooLarge,
            ProbeFault::NotUnderstood,
            ProbeFault::OtherFactory,
            ProbeFault::Unusable,
        ];
        faults.extend(probes.map(Fault::Probe));
        let words = [
            PortWord::Old,
            PortWord::Ahead,
            PortWord::Missing,
            PortWord::Clock,
        ];
        faults.extend(words.map(Fault::PortShut));
        faults.extend([ClosedWord::LogLost, ClosedWord::Unknown].map(Fault::StoreClosed));
        let words = [
            UnlistedWord::ListLost,
            UnlistedWord::ListShort,
            UnlistedWord::Unknown,
        ];
        faults.extend(words.map(Fault::Unlisted));
        faults.extend([
            Fault::Record(RecordError::Busy),
            Fault::Record(RecordError::Missing),
            Fault::Record(RecordError::NotWritten),
            Fault::Record(RecordError::Open),
            Fault::ClocksApart(400),
            Fault::CertWaits(pin.clone()),
            Fault::CertBroken,
            Fault::StrangePin {
                pin,
                place: Place::Current,
            },
            Fault::PortShut(PortWord::Unknown),
            Fault::NoCertificate,
            Fault::CertNotTaken(NotTaken::EndsSoon),
            Fault::KeyNotTaken(Reader::Watch, NotTaken::EndsSoon),
            Fault::KeyGone(Reader::Watch),
            Fault::KeyUnknown(Reader::Watch),
            Fault::KeyEnd(Reader::Watch),
            Fault::KeyNotRemoved(Reader::Watch),
            Fault::KeyFile(Reader::Watch, PlaceFault::Missing),
            Fault::Contradicts,
            Fault::Changed,
            Fault::TooLong,
        ]);
        let of_the_pass = [By::Pass, By::LeftOver];
        let of_a_person = [
            By::On,
            By::First,
            By::Learn,
            By::Keys,
            By::Confirm,
            By::ConfirmMcp,
        ];
        for fault in &faults {
            for by in of_the_pass.into_iter().chain(of_a_person) {
                let said = told(Path::new("/r"), "acme", fault, by);
                let when = format!("{by:?}, {fault:?}: {said}");
                assert_eq!(redact::mask(&said), said);
                assert!(
                    !said.contains('\n') && said.matches(NEXT).count() == 1,
                    "{when}"
                );
                let step = said.split_once(NEXT).unwrap().1;
                let waits = step.contains("hourly pass");
                // An old key that was to go is asked for by each pass over HTTPS.
                let is_own = matches!(fault, Fault::KeyMayStay(..)) && by != By::On;
                assert!(!waits || of_the_pass.contains(&by) || is_own, "{when}");
                assert!(!waits || may_pass(fault), "{when}");
                let again = step.contains("the same command again");
                assert!(!again || of_a_person.contains(&by), "{when}");
            }
        }
    }

    /// What a person has to act on is never taken for one that passes.
    #[test]
    fn a_strange_pin_a_key_gone_a_closed_store_and_an_old_state_want_a_person() {
        let pin = CertPin::new(&"0a".repeat(32)).unwrap();
        let strange = |place| Fault::StrangePin {
            pin: pin.clone(),
            place,
        };
        for fault in [
            strange(Place::Current),
            Fault::KeyGone(Reader::Watch),
            Fault::StoreClosed(ClosedWord::LogLost),
            Fault::PortShut(PortWord::Old),
            Fault::PortShut(PortWord::Missing),
            Fault::Probe(ProbeFault::WrongPin { seen: None }),
            Fault::Probe(ProbeFault::Ended),
            Fault::Record(RecordError::Missing),
        ] {
            assert!(!may_pass(&fault), "{fault}");
        }
        for fault in [
            Fault::Unasked(Unasked::Off(1)),
            Fault::Unasked(Unasked::Slow),
            Fault::Probe(ProbeFault::Busy),
            Fault::Record(RecordError::Busy),
            Fault::TooLong,
            strange(Place::Next),
        ] {
            assert!(may_pass(&fault), "{fault}");
        }
    }

    /// Each fault has one line with one next step, and the step never sends a
    /// person to a confirm, a yes or new keys where that would let somebody in.
    #[test]
    fn each_fault_has_one_line_and_one_next_step() {
        const LASTS: &str = "none now, the next hourly pass looks again. Where it lasts, as the \
                             factory's user in its machine: systemctl --user restart \
                             tehas-read.service";
        let pin = CertPin::new(&"0a".repeat(32)).unwrap();
        let strange = |place| Fault::StrangePin {
            pin: pin.clone(),
            place,
        };
        let record = |e| Fault::Record(e);
        let shared = |what| {
            record(RecordError::Shared {
                what,
                factory: "acme".to_owned(),
                other: "beta".to_owned(),
            })
        };
        let probe = Fault::Probe;
        let faults = [
            (
                record(RecordError::Missing),
                "sudo industry read first acme",
            ),
            (
                record(RecordError::Damaged("its form")),
                "move /r/acme/record.json to another folder, then sudo industry read first acme",
            ),
            (shared("a key"), "sudo industry read keys acme"),
            (shared("a pin"), "sudo industry read learn acme"),
            (record(RecordError::Busy), "none now, the next hourly pass"),
            (Fault::NotHttps, "sudo industry read on acme"),
            (
                Fault::Unasked(Unasked::Off(1)),
                "sudo industry factory start acme",
            ),
            (Fault::ClocksApart(400), "set the clock"),
            (Fault::NoCertificate, "sudo industry read confirm"),
            (strange(Place::Current), "sudo industry read learn acme"),
            (strange(Place::Next), "none is needed"),
            (Fault::PortShut(PortWord::Old), "sudo industry read confirm"),
            (
                Fault::PortShut(PortWord::Clock),
                "set the clock of acme's machine",
            ),
            (
                Fault::PortShut(PortWord::Unknown),
                "what the factory's manual",
            ),
            (probe(ProbeFault::Shut), "sudo industry read confirm"),
            (
                probe(ProbeFault::WrongPin { seen: None }),
                "find out who answers",
            ),
            (
                probe(ProbeFault::Ended),
                "as the factory's user in its machine: tehas read-cert make, then",
            ),
            (
                Fault::CertNotTaken(NotTaken::EndsSoon),
                "as the factory's user in its machine: tehas read-cert make, then",
            ),
            (
                probe(ProbeFault::KeyRefused(401)),
                "sudo industry read keys acme",
            ),
            (probe(ProbeFault::Slow), LASTS),
            (probe(ProbeFault::Busy), LASTS),
            (probe(ProbeFault::Declined(503)), LASTS),
            (probe(ProbeFault::TooLarge), LASTS),
            (probe(ProbeFault::NotUnderstood), LASTS),
            (
                Fault::KeyGone(Reader::Watch),
                "sudo industry read keys acme, once",
            ),
            (
                Fault::KeyFile(Reader::Session, PlaceFault::Missing),
                "sudo industry read keys acme",
            ),
            (
                Fault::KeyFile(Reader::Session, PlaceFault::Slow),
                "sudo industry workshop create",
            ),
            (
                Fault::StoreClosed(ClosedWord::LogLost),
                "as the factory's user in its machine: tehas read-key remove --all, and run it",
            ),
        ];
        for (fault, step) in faults {
            let said = told(Path::new("/r"), "acme", &fault, By::Pass);
            assert!(said.starts_with("factory acme: "), "{said}");
            assert_eq!(said.matches(NEXT).count(), 1, "{said}");
            assert!(!said.contains('\n'), "{said}");
            let after = said.split_once(NEXT).unwrap().1;
            assert!(after.starts_with(step), "{said}");
        }
    }
}
