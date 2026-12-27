//! How a value stands in a column: JSON, with words that stay the same from
//! release to release. The types here mirror those of the rules one for one,
//! so a variant added there does not build until it is written here.

use std::collections::HashSet;

use managers::{
    About, Action, Audience, By, Did, Doubt, Grounds, Manager, MatterNo, MatterState, QuestionNo,
    RecordNo, Subject, UndoWay, action,
};
use messages::{FactoryName, Id, Login, TicketRef};
use queue::{Move, Order};
use serde::{Deserialize, Serialize};
use tehas_ports::{ChangeNo, CommitId, Sha256, TicketKey};

use crate::Error;

/// A value that has a column of its own.
pub(crate) trait Column: Sized {
    fn text(&self) -> Result<String, Error>;
    fn read(text: &str) -> Result<Self, Error>;
}

fn unreadable(e: serde_json::Error) -> Error {
    Error::Unreadable(e.to_string())
}

macro_rules! column {
    ($($value:ty as $row:ty),* $(,)?) => {$(
        impl Column for $value {
            fn text(&self) -> Result<String, Error> {
                let mut out = Vec::new();
                let mut json = serde_json::Serializer::new(&mut out);
                <$row>::serialize(self, &mut json).map_err(unreadable)?;
                String::from_utf8(out).map_err(|e| Error::Unreadable(e.to_string()))
            }

            fn read(text: &str) -> Result<Self, Error> {
                let mut json = serde_json::Deserializer::from_str(text);
                let value = <$row>::deserialize(&mut json).map_err(unreadable)?;
                json.end().map_err(unreadable)?;
                Ok(value)
            }
        }
    )*};
}

column!(
    Manager as ManagerRow,
    About as AboutRow,
    Audience as AudienceRow,
    By as ByRow,
    Did as DidRow,
    Grounds as GroundsRow,
    MatterState as StateRow,
    Subject as SubjectRow,
    UndoWay as WayRow,
);

/// Names and numbers whose types keep their fields to themselves.
macro_rules! simple {
    ($($name:ident: $value:ty as $plain:ty, $out:expr, $back:expr;)*) => {$(
        mod $name {
            use super::*;
            use serde::de::Error as _;
            use serde::{Deserializer, Serializer};

            pub fn serialize<S: Serializer>(value: &$value, s: S) -> Result<S::Ok, S::Error> {
                let plain: $plain = $out(value);
                plain.serialize(s)
            }

            pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<$value, D::Error> {
                let plain = <$plain>::deserialize(d)?;
                $back(plain).ok_or_else(|| D::Error::custom(concat!("no ", stringify!($name))))
            }
        }
    )*};
}

simple!(
    factory: FactoryName as String, |f: &FactoryName| f.as_str().to_owned(), |t: String| Some(FactoryName::new(t));
    login: Login as String, |l: &Login| l.as_str().to_owned(), |t: String| Login::new(&t);
    message: Id as u64, |i: &Id| i.0, |n| Some(Id(n));
    record: RecordNo as u64, |n: &RecordNo| n.get(), RecordNo::new;
    matter: MatterNo as u64, |n: &MatterNo| n.get(), MatterNo::new;
    question: Option<QuestionNo> as Option<u64>, |n: &Option<QuestionNo>| n.map(QuestionNo::get), |n: Option<u64>| match n {
        Some(n) => QuestionNo::new(n).map(Some),
        None => Some(None),
    };
    act: Action as String, |a: &Action| a.as_str().to_owned(), |t: String| action(&t).ok();
);

#[derive(Serialize, Deserialize)]
#[serde(remote = "Manager", rename_all = "kebab-case")]
enum ManagerRow {
    Project(#[serde(with = "factory")] FactoryName),
    Program,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "TicketRef")]
struct TicketRow {
    #[serde(with = "factory")]
    factory: FactoryName,
    ticket: TicketKey,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "About", rename_all = "kebab-case")]
enum AboutRow {
    Matter(#[serde(with = "matter")] MatterNo),
    Overdue(#[serde(with = "message")] Id),
    Refused {
        #[serde(with = "TicketRow")]
        by: TicketRef,
        #[serde(with = "record")]
        record: RecordNo,
    },
    Rounds(#[serde(with = "message")] Id),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Audience", rename_all = "kebab-case")]
enum AudienceRow {
    Factory(#[serde(with = "factory")] FactoryName),
    Industry,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "By", rename_all = "kebab-case")]
enum ByRow {
    Manager(#[serde(with = "ManagerRow")] Manager),
    Person(#[serde(with = "login")] Login),
    Industry,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Did", rename_all = "kebab-case")]
enum DidRow {
    Action(#[serde(with = "act")] Action),
    Refuse(#[serde(with = "act")] Action),
    Answer(usize),
    Undo(#[serde(with = "record")] RecordNo),
    StepBack,
    Restore,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Grounds", rename_all = "kebab-case")]
enum GroundsRow {
    Charter {
        line: String,
        version: Sha256,
    },
    Press {
        #[serde(with = "login")]
        login: Login,
        #[serde(with = "question")]
        question: Option<QuestionNo>,
    },
    Rule,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "MatterState", rename_all = "kebab-case")]
enum StateRow {
    Proposed,
    Decided(#[serde(with = "record")] RecordNo),
    Refused(#[serde(with = "record")] RecordNo),
    Stale,
    Withdrawn,
    Undone(#[serde(with = "record")] RecordNo),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Subject", rename_all = "kebab-case")]
enum SubjectRow {
    Ticket {
        #[serde(with = "TicketRow")]
        ticket: TicketRef,
        title: Sha256,
        body: Sha256,
    },
    Change {
        #[serde(with = "factory")]
        factory: FactoryName,
        change: ChangeNo,
        commit: CommitId,
    },
    Order {
        #[serde(with = "factory")]
        factory: FactoryName,
        before: Order,
        moved: Move,
        after: Order,
    },
    Between {
        text: Sha256,
    },
    Mode {
        #[serde(with = "ManagerRow")]
        manager: Manager,
        #[serde(with = "act")]
        action: Action,
    },
    About(#[serde(with = "AboutRow")] About),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "UndoWay", rename_all = "kebab-case")]
enum WayRow {
    SetOrder(Order),
    Reopen(#[serde(with = "TicketRow")] TicketRef),
    Note(#[serde(with = "TicketRow")] TicketRef),
    AskPerson(#[serde(with = "DoubtRow")] Doubt),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Doubt", rename_all = "kebab-case")]
enum DoubtRow {
    Moved,
    NotRead,
    NoPlan,
    NoProgram,
}

#[derive(Serialize, Deserialize)]
struct OneTicket(#[serde(with = "TicketRow")] TicketRef);

impl Column for HashSet<TicketRef> {
    fn text(&self) -> Result<String, Error> {
        let all: Vec<OneTicket> = self.iter().cloned().map(OneTicket).collect();
        serde_json::to_string(&all).map_err(unreadable)
    }

    fn read(text: &str) -> Result<Self, Error> {
        let all: Vec<OneTicket> = serde_json::from_str(text).map_err(unreadable)?;
        Ok(all.into_iter().map(|t| t.0).collect())
    }
}

impl Column for Vec<String> {
    fn text(&self) -> Result<String, Error> {
        serde_json::to_string(self).map_err(unreadable)
    }

    fn read(text: &str) -> Result<Self, Error> {
        serde_json::from_str(text).map_err(unreadable)
    }
}
