//! The road the host takes to a factory's reads, chosen from what it knows.
//! The host writes the choice into the factory's record. The programs that
//! read the factory choose nothing: they go the road the record names.
//!
//! No failed read leads from HTTPS back to MCP. Only a factory that answered
//! its features over the command channel, without the word for the interface,
//! does.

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
    /// There is no record yet.
    Nothing,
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
            Err(RecordError::Missing) => Recorded::Nothing,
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
    /// MCP: the factory has no other, or its features were not read and MCP
    /// was the last road.
    Mcp,
    /// MCP for now: the factory has the interface and its setup is not
    /// finished. The doctor says so.
    McpUnfinished,
    /// HTTPS from here on: one read worked, and the record is to say so.
    MoveToHttps,
    /// HTTPS, however the last read went.
    Https,
    /// MCP again: the factory said that it has no interface any more. The
    /// record is to say so.
    BackToMcp,
    Stop(NoRoad),
}

/// Why no read is made at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRoad {
    /// The record is there and cannot be used. A person looks at it.
    DamagedRecord,
    /// No record names a last road, and the features were not read.
    NothingKnown,
}

/// The road to a factory of which this is known.
pub fn choose(features: Features, recorded: Recorded, last: LastRead) -> Choice {
    match (recorded, features, last) {
        (Recorded::Damaged, _, _) => Choice::Stop(NoRoad::DamagedRecord),
        (Recorded::Https, Features::Without, _) => Choice::BackToMcp,
        (Recorded::Https, _, _) => Choice::Https,
        (_, Features::Without, _) => Choice::Mcp,
        (Recorded::Nothing, Features::Unread, _) => Choice::Stop(NoRoad::NothingKnown),
        (Recorded::Mcp, Features::Unread, _) => Choice::Mcp,
        (_, Features::With, LastRead::Worked) => Choice::MoveToHttps,
        (_, Features::With, _) => Choice::McpUnfinished,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_has_its_road() {
        use Choice::{BackToMcp, Https, Mcp, McpUnfinished, MoveToHttps, Stop};
        let damaged = Stop(NoRoad::DamagedRecord);
        let nothing = Stop(NoRoad::NothingKnown);
        // For each record and each state of the features: the choice after no
        // read over HTTPS, after one that worked and after one that failed.
        let rows = [
            (Recorded::Nothing, Features::Unread, [nothing; 3]),
            (Recorded::Nothing, Features::Without, [Mcp; 3]),
            (
                Recorded::Nothing,
                Features::With,
                [McpUnfinished, MoveToHttps, McpUnfinished],
            ),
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
    fn only_a_record_that_is_not_there_is_no_record() {
        let of = |e| Recorded::of(&Err(e));
        assert_eq!(of(RecordError::Missing), Recorded::Nothing);
        for e in [
            RecordError::Unreadable,
            RecordError::Damaged("a pin"),
            RecordError::Mixed("a pin"),
        ] {
            assert_eq!(of(e), Recorded::Damaged);
        }
    }
}
