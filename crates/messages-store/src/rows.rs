//! How a value stands in a column: JSON, with words that stay the same from
//! release to release. The types here mirror those of the rules one for one,
//! so a variant added there does not build until it is written here.

use messages::{
    Asker, Body, DoneWhen, FactoryName, Id, Item, Landed, Limit, Login, Made, Receiver, Refusal,
    Request, Rights, Sender, Side, Sides, Start, State, Stop, TicketRef, Unclear, Visibility, Why,
    Write,
};
use serde::{Deserialize, Serialize};
use tehas_ports::{
    CommentId, CommitId, ProjectId, ProjectName, StableId, TagName, TicketKey, WebLink,
};

use crate::Error;
use crate::store::{Errand, Fate, Notice, WriteNo};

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
    Sender as SenderRow,
    Receiver as ReceiverRow,
    TicketRef as TicketRow,
    Body as BodyRow,
    Fate as FateRow,
    Rights as RightsRow,
    Visibility as VisibilityRow,
    Request as RequestRow,
    Asker as AskerRow,
    Item as ItemRow,
    Sides as SidesRow,
    Side as SideRow,
    Write as WriteRow,
    Errand as ErrandRow,
    Notice as NoticeRow,
    Vec<FactoryName> as factories::Row,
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
    factory: FactoryName as String, |f: &FactoryName| f.as_str().to_owned(), |t: String| FactoryName::new(&t);
    login: Login as String, |l: &Login| l.as_str().to_owned(), |t: String| Login::new(&t);
    message: Id as u64, |i: &Id| i.0, |n| Some(Id(n));
    write: WriteNo as i64, |n: &WriteNo| n.0, |n| Some(WriteNo(n));
    start: Option<Start> as Option<(i64, Option<i64>)>,
        |s: &Option<Start>| s.map(|s| (s.at, s.site)),
        |s: Option<(i64, Option<i64>)>| Some(s.map(|(at, site)| Start { at, site }));
);

/// A value that may be missing, in the row of its type.
macro_rules! or_none {
    ($($name:ident: $of:ty as $row:literal),+ $(,)?) => {$(
        mod $name {
            use super::*;
            use serde::{Deserializer, Serializer};

            #[derive(Serialize, Deserialize)]
            struct Row(#[serde(with = $row)] $of);

            pub fn serialize<S: Serializer>(v: &Option<$of>, s: S) -> Result<S::Ok, S::Error> {
                v.clone().map(Row).serialize(s)
            }

            pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<$of>, D::Error> {
                Ok(Option::<Row>::deserialize(d)?.map(|row| row.0))
            }
        }
    )+};
}

or_none!(
    refusal: Refusal as "RefusalRow",
    project: Item as "ItemRow",
    seen: Visibility as "VisibilityRow",
);

mod factories {
    use super::*;
    use serde::de::Error as _;
    use serde::{Deserializer, Serializer};

    /// The names, in their order.
    pub(crate) struct Row;

    impl Row {
        pub fn serialize<S: Serializer>(v: &[FactoryName], s: S) -> Result<S::Ok, S::Error> {
            s.collect_seq(v.iter().map(FactoryName::as_str))
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<FactoryName>, D::Error> {
            let names = Vec::<String>::deserialize(d)?;
            let names = names.iter().map(|name| FactoryName::new(name));
            let names: Option<Vec<FactoryName>> = names.collect();
            names.ok_or_else(|| D::Error::custom("no factory"))
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "TicketRef")]
struct TicketRow {
    #[serde(with = "factory")]
    factory: FactoryName,
    ticket: TicketKey,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Sender", rename_all = "kebab-case")]
enum SenderRow {
    Cycle(#[serde(with = "TicketRow")] TicketRef),
    Millwright(#[serde(with = "factory")] FactoryName),
    ProjectManager(#[serde(with = "factory")] FactoryName),
    ProgramManager,
    Person {
        #[serde(with = "login")]
        login: Login,
        #[serde(with = "factory")]
        at: FactoryName,
    },
    Operator,
    Industry,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Receiver", rename_all = "kebab-case")]
enum ReceiverRow {
    Factory(#[serde(with = "factory")] FactoryName),
    Ticket(#[serde(with = "TicketRow")] TicketRef),
    ProgramManager,
    Operator,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "DoneWhen", rename_all = "kebab-case")]
enum DoneRow {
    Merged,
    Released,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Body", rename_all = "kebab-case")]
enum BodyRow {
    Note {
        text: String,
    },
    Request {
        text: String,
        #[serde(with = "DoneRow")]
        done: DoneWhen,
        express: bool,
    },
    Answer {
        #[serde(with = "message")]
        request: Id,
        text: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Limit", rename_all = "kebab-case")]
enum LimitRow {
    NotesAnHour,
    NotesWaiting,
    RequestsOpen,
    RequestsADay,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Refusal", rename_all = "kebab-case")]
enum RefusalRow {
    WrongBody,
    Empty,
    TooLong(usize),
    HoldsSecret,
    NamesPrivate,
    KeyTaken,
    NotTaken,
    SideNotRead,
    OwnFactory,
    NoReleaseYet,
    NoTicket,
    StillOpen(#[serde(with = "message")] Id),
    SaidNo(#[serde(with = "message")] Id),
    TooMany {
        #[serde(with = "LimitRow")]
        limit: Limit,
        again: Option<i64>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Why", rename_all = "kebab-case")]
enum WhyRow {
    ComesBack,
    LongChain,
    PrivateToPublic,
    AgentsAsk,
    PrivateSide,
    PressedOther,
    OtherRepository,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Fate", rename_all = "kebab-case")]
enum FateRow {
    Open,
    Asks(#[serde(with = "WhyRow")] Why),
    Taken,
    Refused(#[serde(with = "RefusalRow")] Refusal),
    Dropped,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Rights")]
struct RightsRow {
    approves_asking: Option<bool>,
    approves_asked: Option<bool>,
    reads_asked: Option<bool>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Visibility", rename_all = "kebab-case")]
enum VisibilityRow {
    Public,
    Private,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Landed")]
struct LandedRow {
    commit: CommitId,
    tag: Option<TagName>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "State", rename_all = "kebab-case")]
enum StateRow {
    Sent,
    WaitingApproval,
    Building,
    InReview,
    Merged(CommitId),
    Done(#[serde(with = "LandedRow")] Landed),
    Declined,
    Answered { room: Option<WebLink> },
    Withdrawn,
    Unreachable,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Item")]
struct ItemRow {
    project: ProjectName,
    project_id: Option<ProjectId>,
    id: Option<StableId>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Side")]
struct SideRow {
    #[serde(with = "project")]
    project: Option<Item>,
    #[serde(with = "seen")]
    seen: Option<Visibility>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Sides")]
struct SidesRow {
    #[serde(with = "SideRow")]
    from: Side,
    #[serde(with = "SideRow")]
    to: Side,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Asker")]
struct AskerRow {
    #[serde(with = "ItemRow")]
    item: Item,
    seen: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Request")]
struct RequestRow {
    #[serde(with = "message")]
    id: Id,
    #[serde(with = "TicketRow")]
    asking: TicketRef,
    #[serde(with = "AskerRow")]
    asker: Asker,
    #[serde(with = "factory")]
    to: FactoryName,
    issue: TicketKey,
    #[serde(with = "ItemRow")]
    item: Item,
    #[serde(with = "DoneRow")]
    done: DoneWhen,
    #[serde(with = "factories::Row")]
    through: Vec<FactoryName>,
    #[serde(with = "StateRow")]
    state: State,
    since: i64,
    opened: i64,
    followed: bool,
    told: bool,
    unclear: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Start")]
struct StartRow {
    at: i64,
    site: Option<i64>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Made", rename_all = "kebab-case")]
enum MadeRow {
    Issue(TicketKey),
    Comment(CommentId),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Stop", rename_all = "kebab-case")]
enum StopRow {
    NeedsPerson,
    Refused,
    NotSent,
    Past,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Write", rename_all = "kebab-case")]
enum WriteRow {
    Waiting {
        #[serde(with = "start")]
        first: Option<Start>,
        tries: u32,
        lost: u8,
        since: Option<i64>,
    },
    Begun {
        #[serde(with = "StartRow")]
        first: Start,
        tries: u32,
        lost: u8,
        since: Option<i64>,
    },
    Made(#[serde(with = "MadeRow")] Made),
    Stopped(#[serde(with = "StopRow")] Stop),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Errand", rename_all = "kebab-case")]
enum ErrandRow {
    Issue,
    Hold,
    Came(#[serde(with = "StateRow")] State),
    Follows,
    NotNeeded,
    NotFiled(#[serde(with = "refusal")] Option<Refusal>),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Unclear", rename_all = "kebab-case")]
enum UnclearRow {
    IssueNotShown,
    AskingNotShown,
    NoOpening,
    NoCommit,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Notice", rename_all = "kebab-case")]
enum NoticeRow {
    Stopped(
        #[serde(with = "write")] WriteNo,
        #[serde(with = "StopRow")] Stop,
    ),
    Twice(#[serde(with = "write")] WriteNo),
    Unclear(#[serde(with = "UnclearRow")] Unclear),
    Quiet,
    Press(#[serde(with = "WhyRow")] Why),
    NoTicket,
}
