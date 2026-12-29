//! What a person is told of a factory's reads: a line says what is wrong and
//! has one next step, which is a command of industry's or a deed on the host.
//! A factory's own words stand in quotes and are called its words.

use std::path::Path;

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use factory_read::{
    Fault, NotTaken, PlaceFault, PortWord, ProbeFault, Record, RecordError, are_folders_sound,
};

/// The most of a factory's words that one line has.
const MOST: usize = 300;

/// Before the one next step of a line.
pub(super) const NEXT: &str = "Next: ";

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

/// One line on `factory`: what is wrong, and the step out of it.
pub(super) fn line(factory: &str, wrong: &str, next: &str) -> String {
    format!("factory {factory}: {wrong}. {NEXT}{next}")
}

/// One line on `fault` of `factory`, whose record is in the folder `records`.
pub(super) fn told(records: &Path, factory: &str, fault: &Fault) -> String {
    line(factory, &fault.to_string(), &next(records, factory, fault))
}

/// Whether `fault` may pass by itself, so that no person has to act on it yet: a
/// factory that is silent or slow, another command at work, a container that is down.
pub(super) fn may_pass(fault: &Fault) -> bool {
    match fault {
        Fault::Record(RecordError::Busy)
        | Fault::Unasked(_)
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
        | Fault::KeyFile(..) => false,
    }
}

/// The step that makes the folder of the records and that of `factory` such that a
/// record can be changed there. The record stays where it is.
fn closed_again(records: &Path, factory: &str) -> String {
    format!(
        "make {} and {} folders of root's own that nobody else can write in, then the same \
         command again",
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
            "look whether the host's disk is full, then the same command again".to_owned()
        }
        RecordError::Stands | RecordError::Unchanged => "none is needed".to_owned(),
    }
}

/// The one step out of `fault`. It is industry's own, or a deed on a machine:
/// what a factory itself names as a step is never repeated.
fn next(records: &Path, factory: &str, fault: &Fault) -> String {
    let own = |what: &str| format!("sudo industry read {what} {factory}");
    let waits = || "none now, the next hourly pass looks again".to_owned();
    let manual = |what: &str| format!("what the factory's manual says of {what}");
    match fault {
        Fault::Record(e) => of_record(records, factory, e),
        Fault::NotHttps => own("on"),
        Fault::NotMcp => "none is needed".to_owned(),
        Fault::Unasked(_) => {
            format!("sudo industry factory start {factory}, where its machine does not run")
        }
        Fault::ClocksApart(_) => {
            format!("set the clock that is wrong, this host's or that of {factory}'s machine")
        }
        Fault::NoCertificate => {
            "sudo industry read confirm, which starts its read server after your yes".to_owned()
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
        Fault::Probe(why) => of_probe(factory, why),
        Fault::CertNotTaken(NotTaken::EndsSoon | NotTaken::TooLong) | Fault::KeyNotTaken(..) => {
            format!("set the clock of {factory}'s machine")
        }
        Fault::KeyGone(_) => format!("{}, once you know who removed it", own("keys")),
        Fault::KeyUnknown(_) | Fault::KeyEnd(_) => own("keys"),
        Fault::KeyFile(_, PlaceFault::Missing | PlaceFault::Open | PlaceFault::Damaged) => {
            own("keys")
        }
        Fault::KeyFile(..) => "sudo industry workshop create".to_owned(),
        Fault::StoreClosed(_) => {
            format!(
                "{}; no command of industry's opens it",
                manual("a closed store of keys")
            )
        }
        Fault::KeyNotRemoved(_) | Fault::Contradicts | Fault::TooLong => waits(),
        Fault::Changed => "the same command again, which shows what it is now".to_owned(),
    }
}

fn of_probe(factory: &str, why: &ProbeFault) -> String {
    let own = |what: &str| format!("sudo industry read {what} {factory}");
    match why {
        ProbeFault::Shut => {
            "sudo industry read confirm, which starts its read server after your yes".to_owned()
        }
        ProbeFault::WrongPin { .. } => format!(
            "find out who answers at the address of {factory}'s machine; nothing is read and no \
             key is sent until its own certificate is shown there"
        ),
        ProbeFault::Ended => format!(
            "make another certificate and switch to it, by the factory's manual, then {}",
            own("learn")
        ),
        ProbeFault::KeyRefused(_) | ProbeFault::Unusable => own("keys"),
        ProbeFault::OtherFactory => format!(
            "hold TEHAS_REPO in factories/{factory}/instance.env of the settings against the \
             repository that the factory works on"
        ),
        ProbeFault::Declined(_)
        | ProbeFault::Busy
        | ProbeFault::Slow
        | ProbeFault::TooLarge
        | ProbeFault::NotUnderstood => "none now, the next hourly pass looks again".to_owned(),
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
            Fault::Unasked(Unasked::NotRun),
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
            (record(RecordError::Busy), "the same command again"),
            (Fault::NotHttps, "sudo industry read on acme"),
            (
                Fault::Unasked(Unasked::NotRun),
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
            (probe(ProbeFault::Ended), "make another certificate"),
            (
                probe(ProbeFault::KeyRefused(401)),
                "sudo industry read keys acme",
            ),
            (probe(ProbeFault::Busy), "none now, the next hourly pass"),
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
                "what the factory's manual says of a closed store of keys; no command",
            ),
        ];
        for (fault, step) in faults {
            let said = told(Path::new("/r"), "acme", &fault);
            assert!(said.starts_with("factory acme: "), "{said}");
            assert_eq!(said.matches(NEXT).count(), 1, "{said}");
            assert!(!said.contains('\n'), "{said}");
            let after = said.split_once(NEXT).unwrap().1;
            assert!(after.starts_with(step), "{said}");
        }
    }
}
