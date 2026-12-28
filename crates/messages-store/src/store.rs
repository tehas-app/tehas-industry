//! The file, and what can be done with it. Each call is one transaction that
//! takes the write lock before it reads, so two callers at once come one
//! after the other, and a program killed in between leaves nothing half done.

use std::path::{Path, PathBuf};
use std::time::Duration;

use messages::{
    Again, Asker, Body, Counts, FactoryName, Id, Item, Kind, Login, Made, News, Press, Put, Reach,
    Reading, Receiver, Refusal, Request, RequestLimits, Seconds, Seen, Sender, Sides, Start, State,
    Step, Stop, TextSum, Token, Unclear, Verdict, Why, Write, again, answer_text, chain, within,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use tehas_ports::{AccountId, Sha256, StableId};

use crate::rows::Column;
use crate::{Error, Lock};

/// The version of the tables below.
const VERSION: i64 = 1;

/// How long a call waits for another one's transaction.
const BUSY: Duration = Duration::from_secs(5);

const HOUR: Seconds = 60 * 60;
const DAY: Seconds = 24 * HOUR;

/// No row is ever deleted or replaced, and what a row was made with never
/// changes. The triggers refuse it from any program. REPLACE fires no DELETE
/// trigger on a plain connection, so an INSERT over a row is refused by a
/// trigger of its own, by each key it could replace a row by.
const SCHEMA: &str = "
CREATE TABLE message_puts (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    sender    TEXT NOT NULL,
    factory   TEXT,
    receiver  TEXT NOT NULL,
    about     TEXT,
    key       TEXT,
    kind      TEXT NOT NULL,
    body      TEXT NOT NULL,
    through   TEXT NOT NULL,
    at        INTEGER NOT NULL,
    fate      TEXT NOT NULL,
    delivered INTEGER,
    put_in    TEXT NOT NULL,
    asker     TEXT,
    UNIQUE (sender, key)
);
CREATE TRIGGER message_puts_once BEFORE INSERT ON message_puts
WHEN EXISTS (SELECT 1 FROM message_puts
             WHERE id = NEW.id OR (sender = NEW.sender AND key = NEW.key))
BEGIN SELECT RAISE(ABORT, 'a message is never replaced'); END;
CREATE TRIGGER message_puts_stay BEFORE UPDATE ON message_puts
WHEN OLD.id IS NOT NEW.id OR OLD.sender IS NOT NEW.sender OR OLD.factory IS NOT NEW.factory
  OR OLD.receiver IS NOT NEW.receiver OR OLD.about IS NOT NEW.about OR OLD.key IS NOT NEW.key
  OR OLD.kind IS NOT NEW.kind OR OLD.body IS NOT NEW.body OR OLD.through IS NOT NEW.through
  OR OLD.at IS NOT NEW.at OR OLD.put_in IS NOT NEW.put_in
  OR (OLD.asker IS NOT NULL AND OLD.asker IS NOT NEW.asker)
BEGIN SELECT RAISE(ABORT, 'a message is never changed'); END;
CREATE TRIGGER message_puts_last BEFORE DELETE ON message_puts
BEGIN SELECT RAISE(ABORT, 'a message is never deleted'); END;
CREATE TABLE message_presses (
    no         INTEGER PRIMARY KEY AUTOINCREMENT,
    message    INTEGER NOT NULL,
    login      TEXT NOT NULL,
    account    TEXT NOT NULL,
    at         INTEGER NOT NULL,
    sum        TEXT NOT NULL,
    rights     TEXT NOT NULL,
    shown_from TEXT NOT NULL,
    shown_to   TEXT NOT NULL
);
CREATE TRIGGER message_presses_once BEFORE INSERT ON message_presses
WHEN EXISTS (SELECT 1 FROM message_presses WHERE no = NEW.no)
BEGIN SELECT RAISE(ABORT, 'a press is never replaced'); END;
CREATE TRIGGER message_presses_stay BEFORE UPDATE ON message_presses
BEGIN SELECT RAISE(ABORT, 'a press is never changed'); END;
CREATE TRIGGER message_presses_last BEFORE DELETE ON message_presses
BEGIN SELECT RAISE(ABORT, 'a press is never deleted'); END;
CREATE TABLE message_requests (
    message INTEGER PRIMARY KEY,
    request TEXT NOT NULL,
    steps   INTEGER NOT NULL
);
CREATE TRIGGER message_requests_once BEFORE INSERT ON message_requests
WHEN EXISTS (SELECT 1 FROM message_requests WHERE message = NEW.message)
BEGIN SELECT RAISE(ABORT, 'a request is never replaced'); END;
CREATE TRIGGER message_requests_stay BEFORE UPDATE ON message_requests
WHEN OLD.message IS NOT NEW.message OR NEW.steps < OLD.steps
BEGIN SELECT RAISE(ABORT, 'a request keeps its message, and its steps never fall'); END;
CREATE TRIGGER message_requests_last BEFORE DELETE ON message_requests
BEGIN SELECT RAISE(ABORT, 'a request is never deleted'); END;
CREATE TABLE message_writes (
    no      INTEGER PRIMARY KEY AUTOINCREMENT,
    message INTEGER NOT NULL,
    purpose TEXT NOT NULL,
    step    INTEGER NOT NULL,
    errand  TEXT NOT NULL,
    token   INTEGER NOT NULL UNIQUE DEFAULT (random()),
    account TEXT,
    project TEXT,
    state   TEXT NOT NULL,
    made    INTEGER NOT NULL DEFAULT 0,
    dropped INTEGER NOT NULL DEFAULT 0,
    UNIQUE (message, purpose, step)
);
CREATE TRIGGER message_writes_once BEFORE INSERT ON message_writes
WHEN EXISTS (SELECT 1 FROM message_writes
             WHERE no = NEW.no OR token = NEW.token
                OR (message = NEW.message AND purpose = NEW.purpose AND step = NEW.step))
BEGIN SELECT RAISE(ABORT, 'a write is never replaced'); END;
CREATE TRIGGER message_writes_stay BEFORE UPDATE ON message_writes
WHEN OLD.made OR OLD.no IS NOT NEW.no OR OLD.message IS NOT NEW.message
  OR OLD.purpose IS NOT NEW.purpose OR OLD.step IS NOT NEW.step
  OR OLD.errand IS NOT NEW.errand OR OLD.token IS NOT NEW.token
BEGIN SELECT RAISE(ABORT, 'what a write made is never changed, nor its token'); END;
CREATE TRIGGER message_writes_last BEFORE DELETE ON message_writes
BEGIN SELECT RAISE(ABORT, 'a write is never deleted'); END;
CREATE TABLE message_limits (
    sender TEXT NOT NULL,
    hour   INTEGER NOT NULL,
    PRIMARY KEY (sender, hour)
) WITHOUT ROWID;
CREATE TRIGGER message_limits_once BEFORE INSERT ON message_limits
WHEN EXISTS (SELECT 1 FROM message_limits WHERE sender = NEW.sender AND hour = NEW.hour)
BEGIN SELECT RAISE(ABORT, 'it was told in this hour'); END;
CREATE TRIGGER message_limits_stay BEFORE UPDATE ON message_limits
BEGIN SELECT RAISE(ABORT, 'what was told is never changed'); END;
CREATE TRIGGER message_limits_last BEFORE DELETE ON message_limits
BEGIN SELECT RAISE(ABORT, 'what was told is never deleted'); END;
CREATE TABLE message_notices (
    no      INTEGER PRIMARY KEY AUTOINCREMENT,
    message INTEGER NOT NULL,
    what    TEXT NOT NULL,
    at      INTEGER NOT NULL,
    told    INTEGER
);
CREATE TRIGGER message_notices_once BEFORE INSERT ON message_notices
WHEN EXISTS (SELECT 1 FROM message_notices WHERE no = NEW.no)
BEGIN SELECT RAISE(ABORT, 'a notice is never replaced'); END;
CREATE TRIGGER message_notices_stay BEFORE UPDATE ON message_notices
WHEN OLD.told IS NOT NULL OR OLD.no IS NOT NEW.no OR OLD.message IS NOT NEW.message
  OR OLD.what IS NOT NEW.what OR OLD.at IS NOT NEW.at
BEGIN SELECT RAISE(ABORT, 'a notice is told once'); END;
CREATE TRIGGER message_notices_last BEFORE DELETE ON message_notices
BEGIN SELECT RAISE(ABORT, 'a notice is never deleted'); END;
";

/// What became of putting a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placed {
    New(Id),
    /// It was put before, under this id.
    Same(Id),
    Refused {
        why: Refusal,
        /// Whether to tell the sender. A limit is told once an hour.
        tell: bool,
    },
}

/// How far a message is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Nothing was decided yet, or not everything could be read for it.
    Open,
    Asks(Why),
    Taken,
    Refused(Refusal),
    /// The sender needs it no longer.
    Dropped,
}

impl Fate {
    /// Whether it is over, and never goes.
    fn dead(&self) -> bool {
        matches!(self, Fate::Refused(_) | Fate::Dropped)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: Id,
    pub put: Put,
    /// What [`messages::chain`] gave when it was put.
    pub through: Vec<FactoryName>,
    pub at: Seconds,
    pub fate: Fate,
    /// The two sides as they were when it was put.
    pub put_in: Sides,
    /// The asking ticket, once it was read for this request.
    pub asker: Option<Asker>,
}

/// A press, and the account the site gave for the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pressed {
    pub press: Press,
    pub account: AccountId,
}

/// The number of a write's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WriteNo(pub i64);

/// What a write is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Errand {
    /// The issue of the request.
    Issue,
    /// The comment that holds the asking ticket.
    Hold,
    /// The comment on the asking ticket that the request came to this state.
    Came(State),
    /// The comment there that it follows another issue.
    Follows,
    /// The comment on the filed issue that nobody needs it.
    NotNeeded,
    /// The comment on the asking ticket that a request which was taken is not
    /// filed after all, and why. None: the ticket was closed first.
    NotFiled(Option<Refusal>),
}

impl Errand {
    fn purpose(&self) -> &'static str {
        match self {
            Errand::Issue => "issue",
            Errand::Hold => "hold",
            Errand::Came(_) | Errand::Follows | Errand::NotNeeded | Errand::NotFiled(_) => {
                "comment"
            }
        }
    }

    /// What the comment of `step` is for. None for a step without one.
    fn of(step: &Step) -> Option<Errand> {
        match step {
            Step::To(State::Withdrawn) => Some(Errand::NotNeeded),
            Step::To(state) => {
                answer_text(News::Came(state), Token(0), None, None, None)?;
                Some(Errand::Came(state.clone()))
            }
            Step::Follow(_) => Some(Errand::Follows),
            Step::Tell | Step::Count | Step::Ask(_) | Step::Clear => None,
        }
    }
}

/// A write to the code host, as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Writing {
    pub no: WriteNo,
    pub message: Id,
    pub errand: Errand,
    pub token: Token,
    /// The account it was begun as.
    pub account: Option<AccountId>,
    /// The project it was begun in.
    pub project: Option<Item>,
    pub write: Write,
    /// No later one tells of the same request.
    pub last: bool,
}

/// What a person is to be told of a message, once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// A write goes on only by their hand.
    Stopped(WriteNo, Stop),
    /// The code host has a second one of this write.
    Twice(WriteNo),
    /// The request cannot be decided.
    Unclear(Unclear),
    /// Nothing changed for a long time.
    Quiet,
    /// The request waits for their press.
    Press(Why),
    /// The request ended without its issue, and no ticket was told: its
    /// factory works on another repository now, or nobody knows in which one
    /// it was put.
    NoTicket,
}

/// The number of a notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoticeNo(pub i64);

/// A notice that was not told yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told {
    pub no: NoticeNo,
    pub message: Id,
    pub what: Notice,
    pub at: Seconds,
}

/// The rows that read, and the numbers of those that do not: with a word this
/// program does not know, a row is kept and not acted on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rows<T> {
    pub read: Vec<T>,
    pub unread: Vec<i64>,
}

pub struct Store {
    db: Connection,
    lock: PathBuf,
}

impl Store {
    /// The file at `path`, made when it is not there. One of a later release
    /// or of another program is refused and left as it is.
    pub fn open(path: &Path) -> Result<Store, Error> {
        let mut db = Connection::open(path)?;
        db.busy_timeout(BUSY)?;
        if version(&db)? == 0 {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Another one may have made the tables while this one waited.
            if version(&tx)? == 0 {
                let of = "SELECT EXISTS (SELECT 1 FROM sqlite_schema)";
                if tx.query_row(of, [], |r| r.get(0))? {
                    return Err(Error::NotOurs);
                }
                tx.execute_batch(SCHEMA)?;
                tx.pragma_update(None, "user_version", VERSION)?;
                tx.commit()?;
            }
        }
        match version(&db)? {
            VERSION => Ok(Store {
                db,
                lock: path.with_extension("lock"),
            }),
            other => Err(Error::Newer(other)),
        }
    }

    /// The lock that whoever writes to the code host has, or None while
    /// another one has it.
    pub fn lock(&self) -> Result<Option<Lock>, Error> {
        Lock::take(&self.lock)
    }

    fn write(&mut self) -> Result<Transaction<'_>, Error> {
        let how = TransactionBehavior::Immediate;
        Ok(self.db.transaction_with_behavior(how)?)
    }

    /// Keeps a message that passed [`messages::check_body`], unless it was
    /// put before or is one too many. The issue of a request is to be filed
    /// from then on.
    ///
    /// `sides` is what the site says of both now, or [`messages::Side::UNKNOWN`]
    /// where it could not be asked. It stays with the message.
    ///
    /// `reach` is what [`messages::reaches`] said of this message between
    /// these sides. It is asked before all else: a limit, or what was sent
    /// before, would tell of a factory that the sender may not reach. It
    /// counts for one put:
    ///
    /// ```
    /// use messages::{Put, Reach, RequestLimits, Sides};
    /// fn once(s: &mut messages_store::Store, put: &Put, of: &Sides, reach: Reach, l: &RequestLimits) {
    ///     let _ = s.put(put, of, reach, l, 1);
    /// }
    /// ```
    ///
    /// ```compile_fail
    /// use messages::{Put, Reach, RequestLimits, Sides};
    /// fn twice(s: &mut messages_store::Store, put: &Put, of: &Sides, reach: Reach, l: &RequestLimits) {
    ///     let _ = s.put(put, of, reach, l, 1);
    ///     let _ = s.put(put, of, reach, l, 2);
    /// }
    /// ```
    pub fn put(
        &mut self,
        put: &Put,
        sides: &Sides,
        reach: Reach,
        limits: &RequestLimits,
        at: Seconds,
    ) -> Result<Placed, Error> {
        if !reach.is_of(put, sides) {
            return Err(Error::NotAsked);
        }
        if let Err(why) = reach.said() {
            let why = why.clone();
            return Ok(Placed::Refused { why, tell: true });
        }
        let tx = self.write()?;
        match again(put, &before(&tx, put)?) {
            Again::New => {}
            Again::Same(id) => return Ok(Placed::Same(id)),
            Again::Refused(why) => return Ok(Placed::Refused { why, tell: true }),
        }
        if let Err(why) = within(&counts(&tx, put, at)?, limits, put, at) {
            let tell = first_in_hour(&tx, &put.by, at)?;
            tx.commit()?;
            return Ok(Placed::Refused { why, tell });
        }
        let through = match &put.about {
            Some(asking) => chain(asking, &all_requests(&tx)?),
            None => Vec::new(),
        };
        tx.execute(
            "INSERT INTO message_puts
             (sender, factory, receiver, about, key, kind, body, through, at, fate, put_in)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                put.by.text()?,
                put.by.factory().map(FactoryName::as_str),
                put.to.text()?,
                put.about.as_ref().map(Column::text).transpose()?,
                put.key.as_ref().map(messages::Key::as_str),
                put.kind().as_str(),
                Column::text(&put.body)?,
                through.text()?,
                at,
                Fate::Open.text()?,
                sides.text()?,
            ],
        )?;
        let id = id(tx.last_insert_rowid())?;
        if put.kind() == Kind::Request {
            add_write(&tx, id, 0, &Errand::Issue)?;
        }
        tx.commit()?;
        Ok(Placed::New(id))
    }

    pub fn message(&self, of: Id) -> Result<Option<Message>, Error> {
        message(&self.db, of)
    }

    /// The messages that nothing final was decided on, the oldest first.
    pub fn undecided(&self) -> Result<Rows<Message>, Error> {
        let all = format!("SELECT {MESSAGE} FROM message_puts ORDER BY id");
        let mut rows = rows(&self.db, &all, [], read_message)?;
        rows.read
            .retain(|m| matches!(m.fate, Fate::Open | Fate::Asks(_)));
        Ok(rows)
    }

    /// Keeps what [`messages::way`] said. A refusal is final, and the issue
    /// it was for is not filed, which is told on its ticket. A person is told
    /// once that it waits for them. A refusal for a side that was not read is
    /// none: the message stays as it is.
    pub fn decided(&mut self, of: Id, verdict: &Verdict, at: Seconds) -> Result<(), Error> {
        let fate = match verdict {
            Verdict::Take => Fate::Taken,
            Verdict::AskPerson(why) => Fate::Asks(*why),
            Verdict::Refuse(Refusal::SideNotRead) => return Ok(()),
            Verdict::Refuse(why) => Fate::Refused(why.clone()),
        };
        let tx = self.write()?;
        let m = message(&tx, of)?.ok_or(Error::Unknown("message"))?;
        if m.fate == fate {
            return Ok(());
        }
        if m.fate.dead() {
            return Err(Error::Changed);
        }
        let waited = matches!(m.fate, Fate::Asks(_));
        set_fate(&tx, &m, &fate, at)?;
        if let (Fate::Asks(why), false) = (&fate, waited) {
            add_notice(&tx, of, &Notice::Press(*why), at)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The asking ticket needs its request no longer, and the issue was not
    /// sent. False when it may have been: then it is looked for as ever.
    pub fn dropped(&mut self, of: Id, at: Seconds) -> Result<bool, Error> {
        let tx = self.write()?;
        let m = message(&tx, of)?.ok_or(Error::Unknown("message"))?;
        if m.fate.dead() || may_be_made(&tx, of)? {
            return Ok(m.fate.dead());
        }
        set_fate(&tx, &m, &Fate::Dropped, at)?;
        tx.commit()?;
        Ok(true)
    }

    /// The same where the ticket that asked is not behind its name any more. A
    /// person is told, and no ticket.
    pub fn elsewhere(&mut self, of: Id, at: Seconds) -> Result<bool, Error> {
        let tx = self.write()?;
        let m = message(&tx, of)?.ok_or(Error::Unknown("message"))?;
        if m.fate.dead() || may_be_made(&tx, of)? {
            return Ok(m.fate.dead());
        }
        drop_waiting(&tx, of, &Errand::Issue)?;
        keep_fate(&tx, of, &Fate::Dropped)?;
        add_notice(&tx, of, &Notice::NoTicket, at)?;
        tx.commit()?;
        Ok(true)
    }

    /// Keeps which ticket asks, as it was read for the request the first time.
    /// One that is kept stays. [`Error::OtherProject`] when the message was
    /// put in another repository than its ticket is in.
    pub fn asked_by(&mut self, of: Id, asker: &Asker) -> Result<(), Error> {
        let tx = self.write()?;
        let m = message(&tx, of)?.ok_or(Error::Unknown("message"))?;
        let put_in = m.put_in.from.project;
        if put_in.is_some_and(|put_in| !put_in.is_in(&asker.item)) {
            return Err(Error::OtherProject);
        }
        tx.execute(
            "UPDATE message_puts SET asker = ?2 WHERE id = ?1 AND asker IS NULL",
            params![sql(of)?, asker.text()?],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Notes that the receiver has the message.
    pub fn delivered(&mut self, of: Id, at: Seconds) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute(
            "UPDATE message_puts SET delivered = ?2 WHERE id = ?1 AND delivered IS NULL",
            params![sql(of)?, at],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Keeps a person's press. An earlier one stays, and counts no more.
    pub fn press(&mut self, of: Id, press: &Press, account: &AccountId) -> Result<(), Error> {
        let tx = self.write()?;
        message(&tx, of)?.ok_or(Error::Unknown("message"))?;
        tx.execute(
            "INSERT INTO message_presses
             (message, login, account, at, sum, rights, shown_from, shown_to)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                sql(of)?,
                press.by.as_str(),
                account.as_str(),
                press.at,
                press.sum.sha256().as_str(),
                press.rights.text()?,
                press.from.text()?,
                press.to.text()?,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The last press on a message.
    pub fn pressed(&self, of: Id) -> Result<Option<Pressed>, Error> {
        let last = "SELECT login, account, at, sum, rights, shown_from, shown_to
                    FROM message_presses WHERE message = ?1 ORDER BY no DESC LIMIT 1";
        Ok(read_all(&self.db, last, [sql(of)?], read_press)?.pop())
    }

    /// The writes that are to be sent or looked for, the oldest first.
    pub fn writes(&self) -> Result<Rows<Writing>, Error> {
        let mut all = writings(&self.db)?;
        all.read
            .retain(|w| matches!(w.write, Write::Waiting { .. } | Write::Begun { .. }));
        Ok(all)
    }

    /// Keeps that `was` is about to be sent as `account`. [`Error::Changed`]
    /// when it is not as it was read any more: then nothing is sent. `project`
    /// is where it goes.
    pub fn begin(
        &mut self,
        _: &Lock,
        was: &Writing,
        now: Start,
        account: &AccountId,
        project: &Item,
    ) -> Result<Writing, Error> {
        let begun = was.write.begun(now).ok_or(Error::Changed)?;
        // What was lost is looked for among one account's own.
        let kept = !matches!(was.write, Write::Waiting { first: None, .. });
        if kept && was.account.as_ref().is_some_and(|a| a != account) {
            return Err(Error::OtherAccount);
        }
        if kept && was.project.as_ref().is_some_and(|p| p != project) {
            return Err(Error::OtherProject);
        }
        let tx = self.write()?;
        if was.errand == Errand::Issue {
            // The request that it opens keeps which ticket asked.
            let m = message(&tx, was.message)?.ok_or(Error::Unknown("message"))?;
            m.asker.ok_or(Error::Unknown("asking ticket"))?;
        }
        set_write(&tx, was, &begun, Some(account), Some(project))?;
        tx.commit()?;
        Ok(Writing {
            account: Some(account.clone()),
            project: Some(project.clone()),
            write: begun,
            ..was.clone()
        })
    }

    /// Keeps what became of `was`. An issue that was made opens the request,
    /// and a write that stopped is told to a person, as is a second one on
    /// the code host. One that is past is over, and nobody is told.
    pub fn save(
        &mut self,
        _: &Lock,
        was: &Writing,
        new: &Write,
        twice: bool,
        at: Seconds,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        set_write(&tx, was, new, was.account.as_ref(), was.project.as_ref())?;
        if let Write::Stopped(why @ (Stop::NeedsPerson | Stop::Refused | Stop::NotSent)) = new {
            add_notice(&tx, was.message, &Notice::Stopped(was.no, *why), at)?;
        }
        if twice {
            add_notice(&tx, was.message, &Notice::Twice(was.no), at)?;
        }
        if let (Errand::Issue, Write::Made(Made::Issue(issue))) = (&was.errand, new) {
            let m = message(&tx, was.message)?.ok_or(Error::Unknown("message"))?;
            let (Body::Request { done, .. }, Receiver::Factory(to), Some(asking)) =
                (&m.put.body, &m.put.to, &m.put.about)
            else {
                return Err(Error::Unreadable("a request that asks for nothing".into()));
            };
            let (Some(asker), Some(item)) = (&m.asker, &was.project) else {
                return Err(Error::Unknown("asking ticket"));
            };
            let request = Request {
                id: was.message,
                asking: asking.clone(),
                asker: asker.clone(),
                to: to.clone(),
                issue: issue.clone(),
                item: item.clone(),
                done: *done,
                through: m.through.clone(),
                state: State::Sent,
                since: at,
                // The issue is no older than this. Its first reading says it.
                opened: match was.write {
                    Write::Begun { first, .. } => first.site.unwrap_or(0),
                    _ => 0,
                },
                followed: false,
                told: false,
                unclear: 0,
            };
            tx.execute(
                "INSERT INTO message_requests (message, request, steps) VALUES (?1, ?2, 0)",
                params![sql(was.message)?, request.text()?],
            )?;
            if m.fate != Fate::Taken {
                keep_fate(&tx, m.id, &Fate::Taken)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The requests whose issue is filed, those that are over among them.
    pub fn requests(&self) -> Result<Rows<Request>, Error> {
        let all = "SELECT message, request FROM message_requests ORDER BY message";
        rows(&self.db, all, [], |r| value(r, 1))
    }

    /// Keeps the step that `read` made of `was`, with the comment that tells
    /// it or the notice to a person, or none of them. A hold that was not
    /// sent when the request ends is not needed any more.
    pub fn moved(&mut self, was: &Request, step: &Step, read: &Reading) -> Result<Request, Error> {
        let tx = self.write()?;
        let new = was.clone().after(step.clone(), read);
        let changed = tx.execute(
            "UPDATE message_requests SET request = ?3, steps = steps + 1
             WHERE message = ?1 AND request = ?2",
            params![sql(was.id)?, was.text()?, new.text()?],
        )?;
        if changed != 1 {
            return Err(Error::Changed);
        }
        if let Some(errand) = Errand::of(step) {
            let steps = steps(&tx, was.id)?;
            add_write(&tx, was.id, steps, &errand)?;
        }
        match step {
            Step::Ask(why) => add_notice(&tx, was.id, &Notice::Unclear(*why), read.at)?,
            Step::Tell => add_notice(&tx, was.id, &Notice::Quiet, read.at)?,
            _ => {}
        }
        if new.state.ended() {
            drop_waiting(&tx, was.id, &Errand::Hold)?;
        }
        tx.commit()?;
        Ok(new)
    }

    /// Keeps the lasting id of the request's issue, from its first reading.
    /// This is no step.
    pub fn found(&mut self, was: &Request, id: &StableId) -> Result<Request, Error> {
        let tx = self.write()?;
        let mut new = was.clone();
        new.item.id = Some(id.clone());
        let changed = tx.execute(
            "UPDATE message_requests SET request = ?3 WHERE message = ?1 AND request = ?2",
            params![sql(was.id)?, was.text()?, new.text()?],
        )?;
        if changed != 1 {
            return Err(Error::Changed);
        }
        tx.commit()?;
        Ok(new)
    }

    /// The asking ticket of a filed request is to be held. False when that
    /// was said before, or the request is over. A request is held once: who
    /// released it knew why.
    pub fn hold(&mut self, of: Id) -> Result<bool, Error> {
        let tx = self.write()?;
        let request = "SELECT request FROM message_requests WHERE message = ?1";
        let request: Option<Request> = read_all(&tx, request, [sql(of)?], |r| value(r, 0))?.pop();
        let request = request.ok_or(Error::Unknown("request"))?;
        // One that stopped was told to a person, who holds it by hand.
        let there = writes_of(&tx, of)?.iter().any(|w| w.errand == Errand::Hold);
        if there || request.state.ended() {
            return Ok(false);
        }
        let steps = steps(&tx, of)?;
        add_write(&tx, of, steps, &Errand::Hold)?;
        tx.commit()?;
        Ok(true)
    }

    /// What no person was told yet, the oldest first.
    pub fn notices(&self) -> Result<Rows<Told>, Error> {
        let open = "SELECT no, message, what, at FROM message_notices
                    WHERE told IS NULL ORDER BY no";
        rows(&self.db, open, [], |r| {
            Ok(Told {
                no: NoticeNo(r.get(0)?),
                message: id(r.get(1)?)?,
                what: value(r, 2)?,
                at: r.get(3)?,
            })
        })
    }

    /// Notes that a person was told.
    pub fn told(&mut self, no: NoticeNo, at: Seconds) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute(
            "UPDATE message_notices SET told = ?2 WHERE no = ?1 AND told IS NULL",
            params![no.0, at],
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn version(db: &Connection) -> Result<i64, Error> {
    Ok(db.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// What [`again`] asks for: the messages under this key, and each request of
/// the same factory that can still go or went. All of that factory's are
/// read, as one that does not read may be of the same ticket.
fn before(tx: &Transaction, put: &Put) -> Result<Vec<Seen>, Error> {
    let of = format!(
        "SELECT {MESSAGE}, (SELECT request FROM message_requests WHERE message = id)
         FROM message_puts
         WHERE key = ?1 OR (kind NOT IN ('note', 'answer') AND factory = ?2) ORDER BY id"
    );
    let asks = put.kind() == Kind::Request;
    let with = params![
        put.key.as_ref().map(messages::Key::as_str),
        asks.then(|| put.by.factory().map(FactoryName::as_str)),
    ];
    let all = read_all(tx, &of, with, |r| {
        let request: Option<Request> = maybe(r, 12)?;
        Ok((read_message(r)?, request))
    })?;
    let counts = |m: &Message| {
        let same = put.key.is_some() && m.put.key == put.key && m.put.by == put.by;
        same || !m.fate.dead()
    };
    Ok(all
        .into_iter()
        .filter(|(m, _)| counts(m))
        .map(|(m, request)| Seen {
            id: m.id,
            put: m.put,
            state: request.map(|r| r.state),
        })
        .collect())
}

/// What [`within`] asks for.
fn counts(tx: &Transaction, put: &Put, now: Seconds) -> Result<Counts, Error> {
    let mut counts = Counts::default();
    let receiver = put.to.text()?;
    match put.kind() {
        Kind::Note => {
            let to = format!(
                "SELECT {MESSAGE}, delivered FROM message_puts
                 WHERE kind NOT IN ('request', 'answer') AND receiver = ?1
                   AND (delivered IS NULL OR at > ?2)"
            );
            let since = now.saturating_sub(HOUR);
            for (m, waits) in read_all(tx, &to, params![receiver, since], |r| {
                Ok((read_message(r)?, r.get::<_, Option<i64>>(12)?.is_none()))
            })? {
                if by_hand(&m) {
                    continue;
                }
                counts.waiting += usize::from(waits && !m.fate.dead());
                if m.put.by == put.by {
                    counts.notes.push(m.at);
                }
            }
        }
        Kind::Request => {
            let of = format!(
                "SELECT {MESSAGE}, (SELECT request FROM message_requests WHERE message = id)
                 FROM message_puts WHERE kind NOT IN ('note', 'answer') AND factory = ?1"
            );
            let factory = put.by.factory().map(FactoryName::as_str);
            let since = now.saturating_sub(DAY);
            for (m, request) in read_all(tx, &of, params![factory], |r| {
                Ok((read_message(r)?, maybe::<Request>(r, 12)?))
            })? {
                if by_hand(&m) {
                    continue;
                }
                let over = m.fate.dead() || request.is_some_and(|r| r.state.ended());
                counts.open += usize::from(!over && m.put.to == put.to);
                if m.at > since {
                    counts.requests.push(m.at);
                }
            }
        }
        Kind::Answer => {}
    }
    Ok(counts)
}

/// A person's own message is in no count.
fn by_hand(m: &Message) -> bool {
    matches!(m.put.by, Sender::Person { .. })
}

/// Whether this sender was not told of a limit in this hour yet.
fn first_in_hour(tx: &Transaction, by: &Sender, at: Seconds) -> Result<bool, Error> {
    let (sender, hour) = (by.text()?, at.div_euclid(HOUR));
    let there = tx
        .query_row(
            "SELECT 1 FROM message_limits WHERE sender = ?1 AND hour = ?2",
            params![sender, hour],
            |_| Ok(()),
        )
        .optional()?;
    if there.is_none() {
        tx.execute(
            "INSERT INTO message_limits (sender, hour) VALUES (?1, ?2)",
            params![sender, hour],
        )?;
    }
    Ok(there.is_none())
}

/// One that ends without its issue is told on its ticket, once. Where nobody
/// knows which repository that ticket is in, a person is told.
fn set_fate(tx: &Transaction, m: &Message, fate: &Fate, at: Seconds) -> Result<(), Error> {
    let of = m.id;
    if fate.dead() {
        // Its ticket can ask anew then, and there would be two.
        if may_be_made(tx, of)? {
            return Err(Error::Changed);
        }
        drop_waiting(tx, of, &Errand::Issue)?;
        if m.put.kind() == Kind::Request {
            let why = match fate {
                Fate::Refused(why) => Some(why.clone()),
                _ => None,
            };
            if m.asker.is_some() || m.put_in.from.project.is_some() {
                add_write(tx, of, 0, &Errand::NotFiled(why))?;
            } else {
                add_notice(tx, of, &Notice::NoTicket, at)?;
            }
        }
    }
    keep_fate(tx, of, fate)
}

fn keep_fate(tx: &Transaction, of: Id, fate: &Fate) -> Result<(), Error> {
    tx.execute(
        "UPDATE message_puts SET fate = ?2 WHERE id = ?1",
        params![sql(of)?, fate.text()?],
    )?;
    Ok(())
}

/// Whether the issue of a request was begun, whatever became of it.
fn may_be_made(tx: &Transaction, of: Id) -> Result<bool, Error> {
    let issue = |w: &Writing| w.errand == Errand::Issue;
    let waits = |w: &Writing| matches!(w.write, Write::Waiting { .. });
    let own = writes_of(tx, of)?;
    Ok(own.iter().any(|w| issue(w) && !waits(w)))
}

/// Drops the writes of this errand that were not sent. One that was begun
/// may be made, so it is looked for as ever.
fn drop_waiting(tx: &Transaction, of: Id, errand: &Errand) -> Result<(), Error> {
    for w in writes_of(tx, of)? {
        if w.errand == *errand && matches!(w.write, Write::Waiting { .. }) {
            tx.execute(
                "UPDATE message_writes SET dropped = 1 WHERE no = ?1",
                [w.no.0],
            )?;
        }
    }
    Ok(())
}

fn add_write(tx: &Transaction, of: Id, step: i64, errand: &Errand) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO message_writes (message, purpose, step, errand, state)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            sql(of)?,
            errand.purpose(),
            step,
            errand.text()?,
            Write::NEW.text()?
        ],
    )?;
    Ok(())
}

/// Turns `was` into `new`, if the row is still as it was read.
fn set_write(
    tx: &Transaction,
    was: &Writing,
    new: &Write,
    account: Option<&AccountId>,
    project: Option<&Item>,
) -> Result<(), Error> {
    let changed = tx.execute(
        "UPDATE message_writes SET state = ?3, made = ?4, account = ?5, project = ?6
         WHERE no = ?1 AND state = ?2 AND dropped = 0",
        params![
            was.no.0,
            was.write.text()?,
            new.text()?,
            matches!(new, Write::Made(_)),
            account.map(AccountId::as_str),
            project.map(Column::text).transpose()?,
        ],
    )?;
    if changed == 1 {
        Ok(())
    } else {
        Err(Error::Changed)
    }
}

fn add_notice(tx: &Transaction, of: Id, what: &Notice, at: Seconds) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO message_notices (message, what, at) VALUES (?1, ?2, ?3)",
        params![sql(of)?, what.text()?, at],
    )?;
    Ok(())
}

fn steps(tx: &Transaction, of: Id) -> Result<i64, Error> {
    let of = [sql(of)?];
    let steps = "SELECT steps FROM message_requests WHERE message = ?1";
    Ok(tx.query_row(steps, of, |r| r.get(0))?)
}

/// Every request, or an error when one does not read: a chain that misses
/// one would let a request go around.
fn all_requests(tx: &Transaction) -> Result<Vec<Request>, Error> {
    read_all(tx, "SELECT request FROM message_requests", [], |r| {
        value(r, 0)
    })
}

const MESSAGE: &str = "id, sender, receiver, about, key, body, through, at, fate, kind, asker,
    put_in";

fn message(db: &Connection, of: Id) -> Result<Option<Message>, Error> {
    let one = format!("SELECT {MESSAGE} FROM message_puts WHERE id = ?1");
    Ok(read_all(db, &one, [sql(of)?], read_message)?.pop())
}

const WRITING: &str = "no, message, errand, token, account, state, project,
    NOT EXISTS (SELECT 1 FROM message_writes AS later
                WHERE later.message = message_writes.message
                  AND later.purpose = message_writes.purpose
                  AND later.step > message_writes.step)";

/// Every write that was not dropped.
fn writings(db: &Connection) -> Result<Rows<Writing>, Error> {
    let all = format!("SELECT {WRITING} FROM message_writes WHERE dropped = 0 ORDER BY no");
    rows(db, &all, [], read_writing)
}

/// Those of one message, or an error when one does not read: it is not to be
/// taken as none.
fn writes_of(db: &Connection, of: Id) -> Result<Vec<Writing>, Error> {
    let own = format!("SELECT {WRITING} FROM message_writes WHERE dropped = 0 AND message = ?1");
    read_all(db, &own, [sql(of)?], read_writing)
}

fn read_writing(r: &Row) -> Result<Writing, Error> {
    let token: i64 = r.get(3)?;
    let account: Option<String> = r.get(4)?;
    Ok(Writing {
        no: WriteNo(r.get(0)?),
        message: id(r.get(1)?)?,
        errand: value(r, 2)?,
        token: Token(token.cast_unsigned()),
        account: account.map(AccountId::new),
        write: value(r, 5)?,
        project: maybe(r, 6)?,
        last: r.get(7)?,
    })
}

fn read_message(r: &Row) -> Result<Message, Error> {
    let key: Option<String> = r.get(4)?;
    let key = key.map(messages::Key::new).transpose();
    let kind: String = r.get(9)?;
    let body: Body = value(r, 5)?;
    if body.kind().as_str() != kind {
        return Err(Error::Unreadable(kind));
    }
    Ok(Message {
        id: id(r.get(0)?)?,
        put: Put {
            by: value(r, 1)?,
            to: value(r, 2)?,
            about: maybe(r, 3)?,
            key: key.map_err(|e| Error::Unreadable(e.to_string()))?,
            body,
        },
        through: value(r, 6)?,
        at: r.get(7)?,
        fate: value(r, 8)?,
        asker: maybe(r, 10)?,
        put_in: value(r, 11)?,
    })
}

fn read_press(r: &Row) -> Result<Pressed, Error> {
    let login: String = r.get(0)?;
    let account: String = r.get(1)?;
    let sum: String = r.get(3)?;
    let sum = Sha256::new(sum).map_err(|e| Error::Unreadable(e.to_string()))?;
    Ok(Pressed {
        press: Press {
            by: Login::new(&login).ok_or_else(|| Error::Unreadable("a login".into()))?,
            at: r.get(2)?,
            sum: TextSum::kept(sum),
            rights: value(r, 4)?,
            from: value(r, 5)?,
            to: value(r, 6)?,
        },
        account: AccountId::new(account),
    })
}

/// The rows of `query`, whose first column is the number of each.
fn rows<T>(
    db: &Connection,
    query: &str,
    with: impl rusqlite::Params,
    read: impl Fn(&Row) -> Result<T, Error>,
) -> Result<Rows<T>, Error> {
    let mut all = Rows {
        read: Vec::new(),
        unread: Vec::new(),
    };
    let one = |r: &Row| match read(r) {
        Err(Error::Unreadable(_)) => Ok(Err(r.get(0)?)),
        Err(e) => Err(e),
        Ok(row) => Ok(Ok(row)),
    };
    for row in read_all(db, query, with, one)? {
        match row {
            Ok(row) => all.read.push(row),
            Err(no) => all.unread.push(no),
        }
    }
    Ok(all)
}

fn read_all<T>(
    db: &Connection,
    query: &str,
    with: impl rusqlite::Params,
    read: impl Fn(&Row) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let mut of = db.prepare(query)?;
    let mut rows = of.query(with)?;
    let mut all = Vec::new();
    while let Some(row) = rows.next()? {
        all.push(read(row)?);
    }
    Ok(all)
}

fn value<T: Column>(r: &Row, column: usize) -> Result<T, Error> {
    T::read(&r.get::<_, String>(column)?)
}

fn maybe<T: Column>(r: &Row, column: usize) -> Result<Option<T>, Error> {
    let text: Option<String> = r.get(column)?;
    text.map(|t| T::read(&t)).transpose()
}

fn id(n: i64) -> Result<Id, Error> {
    let n = u64::try_from(n).map_err(|e| Error::Unreadable(e.to_string()))?;
    Ok(Id(n))
}

fn sql(of: Id) -> Result<i64, Error> {
    i64::try_from(of.0).map_err(|_| Error::Unknown("message"))
}
