//! The road the host takes to a factory's reads, chosen from what it knows.
//! The host writes the choice into the factory's record. The programs that
//! read the factory choose nothing: they go the road the record names.
//!
//! No failed read leads from HTTPS back to MCP. Only a factory that answered
//! its features over the command channel, without the word for the interface,
//! does, and only from a sound record. That answer is the factory's own, so a
//! factory can lead its own reads back to MCP, and no other's.
//!
//! A record that is not there is no road, whatever else is known: it cannot be
//! told from one that was lost, and a lost one may have said HTTPS.

use std::fmt;

use crate::FEATURE;
use crate::record::{Record, RecordError, Road};

/// What the factory's `tehas api --json` said of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Features {
    /// It was not read whole: nothing is known.
    Unread,
    /// It was read, and the word is not there.
    Without,
    With,
}

impl Features {
    /// From the words of an answer that was read whole, or none.
    pub fn of(words: Option<&[String]>) -> Features {
        match words {
            None => Features::Unread,
            Some(words) if words.iter().any(|w| w == FEATURE) => Features::With,
            Some(_) => Features::Without,
        }
    }
}

/// What the factory's record says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// There is none, or the folder of the records is not there: it was lost,
    /// or never written.
    Missing,
    /// There is one, and it cannot be used.
    Damaged,
    Mcp,
    Https,
}

impl Recorded {
    pub fn of(read: &Result<Record, RecordError>) -> Recorded {
        match read {
            Ok(record) => match record.road() {
                Road::Mcp => Recorded::Mcp,
                Road::Https(_) => Recorded::Https,
            },
            Err(RecordError::Missing) => Recorded::Missing,
            Err(_) => Recorded::Damaged,
        }
    }
}

/// How the last read over HTTPS went, with the pins and the keys that the
/// factory's setup has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastRead {
    /// None was made: the setup is not that far.
    Nothing,
    Worked,
    Failed,
}

/// The road, and what the host does about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// MCP, as the record says: the factory has no other, or its features were
    /// not read.
    Mcp,
    /// MCP for now, as the record says: the factory has the interface and its
    /// setup is not finished. The doctor says so.
    McpUnfinished,
    /// HTTPS from here on: one read worked, and the record is to say so.
    MoveToHttps,
    /// HTTPS, however the last read went.
    Https,
    /// MCP again: the factory said that it has no interface any more.
    /// [`Record::back_to_mcp`] makes the record say so.
    BackToMcp,
    Stop(NoRoad),
}

/// Why no read is made at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRoad {
    /// The record is there and cannot be used. A person looks at it.
    DamagedRecord,
    /// The record is not there. A person's command writes it.
    NoRecord,
}

impl fmt::Display for NoRoad {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NoRoad::DamagedRecord => {
                "the record of the factory's reads cannot be used: a person has to look at it"
            }
            NoRoad::NoRecord => {
                "the record of the factory's reads was lost or never written: \
                 a person's command has to write it"
            }
        })
    }
}

/// The road to a factory of which this is known.
pub fn choose(features: Features, recorded: Recorded, last: LastRead) -> Choice {
    match (recorded, features, last) {
        (Recorded::Damaged, _, _) => Choice::Stop(NoRoad::DamagedRecord),
        (Recorded::Missing, _, _) => Choice::Stop(NoRoad::NoRecord),
        (Recorded::Https, Features::Without, _) => Choice::BackToMcp,
        (Recorded::Https, _, _) => Choice::Https,
        (Recorded::Mcp, Features::Unread | Features::Without, _) => Choice::Mcp,
        (Recorded::Mcp, Features::With, LastRead::Worked) => Choice::MoveToHttps,
        (Recorded::Mcp, Features::With, _) => Choice::McpUnfinished,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_has_its_road() {
        use Choice::{BackToMcp, Https, Mcp, McpUnfinished, MoveToHttps, Stop};
        let damaged = Stop(NoRoad::DamagedRecord);
        let none = Stop(NoRoad::NoRecord);
        // For each record and each state of the features: the choice after no
        // read over HTTPS, after one that worked and after one that failed.
        let rows = [
            (Recorded::Missing, Features::Unread, [none; 3]),
            (Recorded::Missing, Features::Without, [none; 3]),
            (Recorded::Missing, Features::With, [none; 3]),
            (Recorded::Damaged, Features::Unread, [damaged; 3]),
            (Recorded::Damaged, Features::Without, [damaged; 3]),
            (Recorded::Damaged, Features::With, [damaged; 3]),
            (Recorded::Mcp, Features::Unread, [Mcp; 3]),
            (Recorded::Mcp, Features::Without, [Mcp; 3]),
            (
                Recorded::Mcp,
                Features::With,
                [McpUnfinished, MoveToHttps, McpUnfinished],
            ),
            (Recorded::Https, Features::Unread, [Https; 3]),
            (Recorded::Https, Features::Without, [BackToMcp; 3]),
            (Recorded::Https, Features::With, [Https; 3]),
        ];
        for (recorded, features, choices) in rows {
            let lasts = [LastRead::Nothing, LastRead::Worked, LastRead::Failed];
            for (last, choice) in lasts.into_iter().zip(choices) {
                let got = choose(features, recorded, last);
                assert_eq!(got, choice, "{recorded:?}, {features:?}, {last:?}");
            }
        }
    }

    #[test]
    fn features_that_were_not_read_are_not_features_without_the_word() {
        let words = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        assert_eq!(Features::of(None), Features::Unread);
        assert_eq!(Features::of(Some(&[])), Features::Without);
        let near = words(&["read-interfaces", "Read-Interface"]);
        assert_eq!(Features::of(Some(&near)), Features::Without);
        let has = words(&["answer", "read-interface"]);
        assert_eq!(Features::of(Some(&has)), Features::With);
    }

    #[test]
    fn a_record_that_is_not_there_is_not_a_damaged_one() {
        let of = |e| Recorded::of(&Err(e));
        assert_eq!(of(RecordError::Missing), Recorded::Missing);
        for e in [
            RecordError::Unreadable,
            RecordError::Damaged("a pin"),
            RecordError::Mixed("a pin"),
        ] {
            assert_eq!(of(e), Recorded::Damaged);
        }
    }
}
