//! The file, and what can be done with it. Each call is one transaction that
//! takes the write lock before it reads, so two callers at once come one
//! after the other, and a program killed in between leaves nothing half done.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use managers::{
    About, Action, Audience, By, Charter, Did, Event, Grounds, Manager, Matter, MatterNo,
    MatterState, Now, Opening, Press, Question, QuestionNo, REASON_MAX, Readable, Reason, Record,
    RecordNo, Refusal, Rights, Subject, UndoWay, check_question, chosen, disputed, known,
    may_restore, open, step, step_back_due, stepped_back, undo,
};
use messages::{Login, TicketRef};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use tehas_ports::{At, Sha256};

use crate::Error;
use crate::rows::Column;

/// The version of the tables below.
const VERSION: i64 = 1;

/// How long a call waits for another one's transaction.
const BUSY: Duration = Duration::from_secs(5);

/// A record answers one question and undoes one record at most, and each of
/// both once. The triggers refuse a change of a record from anywhere. REPLACE
/// fires no DELETE trigger on a plain connection, so an INSERT over a record
/// is refused by a trigger of its own.
const SCHEMA: &str = "
CREATE TABLE manager_records (
    no          INTEGER PRIMARY KEY AUTOINCREMENT,
    at          INTEGER NOT NULL,
    made_by     TEXT NOT NULL,
    did         TEXT NOT NULL,
    subject     TEXT NOT NULL,
    grounds     TEXT NOT NULL,
    proposed_by TEXT,
    why         TEXT NOT NULL,
    question    INTEGER UNIQUE,
    undoes      INTEGER UNIQUE,
    way         TEXT
);
CREATE TRIGGER manager_records_stay BEFORE UPDATE ON manager_records
BEGIN SELECT RAISE(ABORT, 'a record is never changed'); END;
CREATE TRIGGER manager_records_last BEFORE DELETE ON manager_records
BEGIN SELECT RAISE(ABORT, 'a record is never deleted'); END;
CREATE TRIGGER manager_records_once BEFORE INSERT ON manager_records
WHEN EXISTS (SELECT 1 FROM manager_records
             WHERE no = NEW.no OR question = NEW.question OR undoes = NEW.undoes)
BEGIN SELECT RAISE(ABORT, 'a record is never replaced'); END;
CREATE TABLE manager_matters (
    no       INTEGER PRIMARY KEY AUTOINCREMENT,
    manager  TEXT NOT NULL,
    action   TEXT NOT NULL,
    subject  TEXT NOT NULL,
    why      TEXT NOT NULL,
    question INTEGER UNIQUE,
    state    TEXT NOT NULL,
    decided  INTEGER UNIQUE
);
CREATE TABLE manager_questions (
    no        INTEGER PRIMARY KEY AUTOINCREMENT,
    about     TEXT NOT NULL UNIQUE,
    audience  TEXT NOT NULL,
    asker     TEXT,
    ask       TEXT NOT NULL,
    choices   TEXT NOT NULL,
    recommend INTEGER NOT NULL,
    agrees    INTEGER,
    reason    TEXT NOT NULL,
    blocks    TEXT NOT NULL,
    asked     INTEGER NOT NULL,
    shown     INTEGER,
    ended     INTEGER
);
CREATE TABLE manager_passes (
    manager TEXT PRIMARY KEY,
    sum     TEXT NOT NULL,
    at      INTEGER NOT NULL
);
";

/// Something a manager wants to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMatter {
    pub manager: Manager,
    pub action: Action,
    pub on: Subject,
    pub why: Reason,
}

/// What a person is asked about a matter. The store says what it is about and
/// who answers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub ask: String,
    pub choices: Vec<String>,
    pub recommend: usize,
    pub agrees: usize,
    pub reason: String,
    pub blocks: HashSet<TicketRef>,
}

/// What became of something a manager wants to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub matter: MatterNo,
    /// With the record, when it is decided.
    pub state: MatterState,
    /// Whether it was opened now. Else it was there, and nothing was written.
    pub new: bool,
}

/// A question that belongs to no matter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewQuestion {
    pub about: About,
    pub to: Audience,
    pub from: Option<Manager>,
    pub ask: String,
    pub choices: Vec<String>,
    pub recommend: usize,
    pub reason: String,
    pub blocks: HashSet<TicketRef>,
}

/// What became of asking a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    New(QuestionNo),
    /// The same thing was asked before, also when that ended.
    Known(QuestionNo),
}

/// A manager's last pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    /// The sum of what it read.
    pub read: Sha256,
    pub at: At,
}

pub struct Store {
    db: Connection,
}

/// A record before it has its number.
struct Draft {
    at: At,
    by: By,
    did: Did,
    on: Subject,
    grounds: Grounds,
    proposed_by: Option<Manager>,
    why: Reason,
    way: Option<UndoWay>,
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
            VERSION => Ok(Store { db }),
            other => Err(Error::Newer(other)),
        }
    }

    fn write(&mut self) -> Result<Transaction<'_>, Error> {
        let how = TransactionBehavior::Immediate;
        Ok(self.db.transaction_with_behavior(how)?)
    }

    /// Asks a person about something a manager wants to do.
    pub fn propose(
        &mut self,
        m: NewMatter,
        q: Proposal,
        c: &Charter,
        now: &Now,
        at: At,
    ) -> Result<Opened, Error> {
        let tx = self.write()?;
        if opening(&tx, &m, c)? == Opening::Refuse {
            return Err(not_allowed(&m));
        }
        if let Some(there) = there(&tx, &m, now)? {
            return Ok(there);
        }
        let no = add_matter(&tx, &m, MatterState::Proposed)?;
        let question = Question {
            // It gets its own number below.
            no: QuestionNo::new(1).ok_or(Error::Unknown("question"))?,
            about: About::Matter(no),
            to: Audience::of(&m.manager),
            from: Some(m.manager),
            ask: q.ask,
            choices: q.choices,
            recommend: q.recommend,
            agrees: Some(q.agrees),
            reason: q.reason,
            blocks: q.blocks,
            asked: at,
            shown: None,
            ended: None,
        };
        let asked = add_question(&tx, &question)?;
        tx.execute(
            "UPDATE manager_matters SET question = ?2 WHERE no = ?1",
            params![sql(no.get())?, sql(asked.get())?],
        )?;
        tx.commit()?;
        Ok(Opened {
            matter: no,
            state: MatterState::Proposed,
            new: true,
        })
    }

    /// Keeps what a manager decided by itself. The act comes after it.
    pub fn decide(
        &mut self,
        m: NewMatter,
        c: &Charter,
        now: &Now,
        at: At,
    ) -> Result<Opened, Error> {
        let tx = self.write()?;
        if opening(&tx, &m, c)? != Opening::Decide {
            return Err(not_allowed(&m));
        }
        if let Some(there) = there(&tx, &m, now)? {
            return Ok(there);
        }
        let draft = Draft {
            at,
            by: By::Manager(m.manager.clone()),
            did: Did::Action(m.action),
            on: m.on.clone(),
            grounds: Grounds::Charter {
                line: Charter::line(&m.manager, m.action),
                version: c.version(),
            },
            proposed_by: None,
            why: m.why.clone(),
            way: None,
        };
        let record = add_record(&tx, draft)?;
        let state = MatterState::Decided(record.no);
        let matter = add_matter(&tx, &m, state)?;
        tx.commit()?;
        Ok(Opened {
            matter,
            state,
            new: true,
        })
    }

    /// Takes a person's press on a question: the record, the end of the
    /// question and the matter's new state, or none of them.
    ///
    /// `read` is what [`managers::readable`] said of this question for this
    /// person. Without it the question is one that is not there, before all
    /// else: that it ended, or that they may not answer it, would tell of it.
    pub fn answer(
        &mut self,
        q: QuestionNo,
        read: Option<Readable>,
        press: &Press,
        at: At,
    ) -> Result<RecordNo, Error> {
        let tx = self.write()?;
        if !read.is_some_and(|r| r.is_of(q, press.who)) {
            return Err(Error::Unknown("question"));
        }
        let question = question(&tx, q)?.ok_or(Error::Unknown("question"))?;
        let mut of = match question.about {
            About::Matter(no) => Some(matter(&tx, no)?.ok_or(Error::Unknown("matter"))?),
            _ => None,
        };
        let did = chosen(&question, of.as_ref(), press)?;
        let (on, why) = match &of {
            Some(m) => (m.on.clone(), m.why.clone()),
            // It names the choice in its words.
            None => (
                Subject::About(question.about.clone()),
                short(&question.choices[press.choice])?,
            ),
        };
        let draft = Draft {
            at,
            by: By::Person(press.who.clone()),
            did,
            on,
            grounds: Grounds::Press {
                login: press.who.clone(),
                question: Some(q),
            },
            proposed_by: question.from.clone(),
            why,
            way: None,
        };
        let record = add_record(&tx, draft)?;
        let no = record.no;
        if let Some(m) = &mut of {
            move_on(&tx, m, &Event::Recorded(record))?.ok_or(Refusal::NotItsMatter)?;
        }
        end_question(&tx, q, at)?;
        tx.commit()?;
        Ok(no)
    }

    /// Asks a person what belongs to no matter, once for each thing.
    pub fn ask(&mut self, q: NewQuestion, at: At) -> Result<Asked, Error> {
        let tx = self.write()?;
        let known: Option<i64> = tx
            .query_row(
                "SELECT no FROM manager_questions WHERE about = ?1",
                [q.about.text()?],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(no) = known {
            return Ok(Asked::Known(number(no, QuestionNo::new)?));
        }
        match &q.about {
            About::Matter(_) => return Err(Refusal::NotItsMatter.into()),
            About::Refused { by, record: no } => {
                let told = record(&tx, *no)?.ok_or(Error::Unknown("record"))?;
                disputed(by, &told, &records_after(&tx, *no)?).ok_or(Refusal::UndoneBefore)?;
            }
            About::Overdue(_) | About::Rounds(_) => {}
        }
        let question = Question {
            // It gets its own number below.
            no: QuestionNo::new(1).ok_or(Error::Unknown("question"))?,
            about: q.about,
            to: q.to,
            from: q.from,
            ask: q.ask,
            choices: q.choices,
            recommend: q.recommend,
            agrees: None,
            reason: q.reason,
            blocks: q.blocks,
            asked: at,
            shown: None,
            ended: None,
        };
        let no = add_question(&tx, &question)?;
        tx.commit()?;
        Ok(Asked::New(no))
    }

    /// Keeps when a question was first shown.
    pub fn show(&mut self, q: QuestionNo, at: At) -> Result<(), Error> {
        let tx = self.write()?;
        question(&tx, q)?.ok_or(Error::Unknown("question"))?;
        tx.execute(
            "UPDATE manager_questions SET shown = ?2 WHERE no = ?1 AND shown IS NULL AND ended IS NULL",
            params![sql(q.get())?, at.secs()],
        )?;
        Ok(tx.commit()?)
    }

    /// Ends a matter nobody answered, by a new reading or because the manager
    /// took it back, and its question with it. The state after it.
    pub fn end(&mut self, m: MatterNo, e: &Event, at: At) -> Result<MatterState, Error> {
        // What a person did comes with its record, by `answer` and `undo`.
        if matches!(e, Event::Recorded(_)) {
            return Err(Refusal::NotItsMatter.into());
        }
        let tx = self.write()?;
        let mut m = matter(&tx, m)?.ok_or(Error::Unknown("matter"))?;
        if move_on(&tx, &mut m, e)?.is_some()
            && let Some(q) = m.question
        {
            end_question(&tx, q, at)?;
        }
        tx.commit()?;
        Ok(m.state)
    }

    /// Gives back an action that stepped back.
    pub fn restore(
        &mut self,
        who: &Manager,
        action: Action,
        by: (&Login, &Rights),
        why: &Reason,
        at: At,
    ) -> Result<RecordNo, Error> {
        let tx = self.write()?;
        let (login, rights) = by;
        may_restore(login, rights, who, action, &records(&tx)?)?;
        let draft = Draft {
            at,
            by: By::Person(login.clone()),
            did: Did::Restore,
            on: Subject::Mode {
                manager: who.clone(),
                action,
            },
            grounds: Grounds::Press {
                login: login.clone(),
                question: None,
            },
            proposed_by: None,
            why: why.clone(),
            way: None,
        };
        let no = add_record(&tx, draft)?.no;
        tx.commit()?;
        Ok(no)
    }

    /// Undoes a decision, once. The way is kept with the record, so that the
    /// act can be tried again without asking again. When it is the reversal
    /// that steps an action back, that is written with it.
    ///
    /// `read` is what [`managers::readable_record`] said of this record for
    /// the person who undoes it. Without it the record is one that is not
    /// there, before all else. A manager needs none: it undoes only its own.
    pub fn undo(
        &mut self,
        r: RecordNo,
        by: (&By, &Rights),
        read: Option<Readable>,
        now: &Now,
        why: &Reason,
        at: At,
    ) -> Result<(RecordNo, UndoWay), Error> {
        let tx = self.write()?;
        let (who, rights) = by;
        if let By::Person(login) = who
            && !read.is_some_and(|x| x.is_of_record(r, login))
        {
            return Err(Error::Unknown("record"));
        }
        let first = record(&tx, r)?.ok_or(Error::Unknown("record"))?;
        let way = undo(who, rights, &first, &records_after(&tx, r)?, now)?;
        let grounds = match who {
            By::Person(login) => Grounds::Press {
                login: login.clone(),
                question: None,
            },
            // What let it decide lets it take the decision back.
            By::Manager(_) | By::Industry => first.grounds.clone(),
        };
        let draft = Draft {
            at,
            by: who.clone(),
            did: Did::Undo(r),
            on: first.on,
            grounds,
            proposed_by: None,
            why: why.clone(),
            way: Some(way.clone()),
        };
        let undoing = add_record(&tx, draft)?;
        let no = undoing.no;
        let of: i64 = tx
            .query_row(
                "SELECT no FROM manager_matters WHERE decided = ?1",
                [sql(r.get())?],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::Unknown("matter"))?;
        let of = number(of, MatterNo::new)?;
        let mut of = matter(&tx, of)?.ok_or(Error::Unknown("matter"))?;
        move_on(&tx, &mut of, &Event::Recorded(undoing))?.ok_or(Refusal::NotItsOwn)?;
        for (manager, action) in step_back_due(&records(&tx)?) {
            let draft = Draft {
                at,
                by: By::Industry,
                did: Did::StepBack,
                on: Subject::Mode { manager, action },
                grounds: Grounds::Rule,
                proposed_by: None,
                why: short("People reversed it twice within 30 days.")?,
                way: None,
            };
            add_record(&tx, draft)?;
        }
        tx.commit()?;
        Ok((no, way))
    }

    /// Keeps that a manager passed, and the sum of what it read.
    pub fn passed(&mut self, who: &Manager, read: &Sha256, at: At) -> Result<(), Error> {
        self.db.execute(
            "INSERT INTO manager_passes (manager, sum, at) VALUES (?1, ?2, ?3)
             ON CONFLICT (manager) DO UPDATE SET sum = excluded.sum, at = excluded.at",
            params![who.text()?, read.as_str(), at.secs()],
        )?;
        Ok(())
    }

    /// A manager's last pass, if it ever made one.
    pub fn last_pass(&self, who: &Manager) -> Result<Option<Pass>, Error> {
        let row: Option<(String, i64)> = self
            .db
            .query_row(
                "SELECT sum, at FROM manager_passes WHERE manager = ?1",
                [who.text()?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(sum, at)| {
            Ok(Pass {
                read: Sha256::new(sum).map_err(|e| Error::Unreadable(e.to_string()))?,
                at: At::new(at),
            })
        })
        .transpose()
    }

    pub fn record(&self, r: RecordNo) -> Result<Option<Record>, Error> {
        record(&self.db, r)
    }

    /// Every record, by its number.
    pub fn records(&self) -> Result<Vec<Record>, Error> {
        records(&self.db)
    }

    /// How the decision that this record undid is undone. None for a record
    /// that undid nothing.
    pub fn way(&self, r: RecordNo) -> Result<Option<UndoWay>, Error> {
        let way: Option<Option<String>> = self
            .db
            .query_row(
                "SELECT way FROM manager_records WHERE no = ?1",
                [sql(r.get())?],
                |r| r.get(0),
            )
            .optional()?;
        way.flatten().map(|way| UndoWay::read(&way)).transpose()
    }

    pub fn matter(&self, m: MatterNo) -> Result<Option<Matter>, Error> {
        matter(&self.db, m)
    }

    pub fn question(&self, q: QuestionNo) -> Result<Option<Question>, Error> {
        question(&self.db, q)
    }

    /// Every question, also those that ended, by its number.
    pub fn questions(&self) -> Result<Vec<Question>, Error> {
        read_all(
            &self.db,
            &format!("SELECT {QUESTION} FROM manager_questions ORDER BY no"),
            [],
            read_question,
        )
    }
}

fn version(db: &Connection) -> Result<i64, Error> {
    Ok(db.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

fn opening(tx: &Transaction, m: &NewMatter, c: &Charter) -> Result<Opening, Error> {
    let back = stepped_back(&records(tx)?);
    Ok(open(c, &back, &m.manager, m.action, &m.on))
}

/// The matter that is there already for what `m` wants.
fn there(tx: &Transaction, m: &NewMatter, now: &Now) -> Result<Option<Opened>, Error> {
    let of = format!("SELECT {MATTER} FROM manager_matters WHERE action = ?1 ORDER BY no");
    let matters = read_all(tx, &of, [m.action.as_str()], read_matter)?;
    let wish = (&m.manager, m.action, &m.on);
    Ok(known(&matters, &records(tx)?, wish, now).map(|m| Opened {
        matter: m.no,
        state: m.state,
        new: false,
    }))
}

fn not_allowed(m: &NewMatter) -> Error {
    Error::NotAllowed(Charter::line(&m.manager, m.action))
}

/// The first [`REASON_MAX`] characters of `text`.
fn short(text: &str) -> Result<Reason, Error> {
    let text: String = text.trim().chars().take(REASON_MAX).collect();
    Reason::new(text).map_err(|e| Error::Unreadable(e.to_string()))
}

fn add_record(tx: &Transaction, d: Draft) -> Result<Record, Error> {
    let question = match d.grounds {
        Grounds::Press { question, .. } => question,
        _ => None,
    };
    let undoes = match d.did {
        Did::Undo(no) => Some(sql(no.get())?),
        _ => None,
    };
    tx.execute(
        "INSERT INTO manager_records
         (at, made_by, did, subject, grounds, proposed_by, why, question, undoes, way)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            d.at.secs(),
            d.by.text()?,
            d.did.text()?,
            d.on.text()?,
            d.grounds.text()?,
            d.proposed_by.as_ref().map(Column::text).transpose()?,
            d.why.as_str(),
            question.map(|q| sql(q.get())).transpose()?,
            undoes,
            d.way.as_ref().map(Column::text).transpose()?,
        ],
    )?;
    Ok(Record {
        no: number(tx.last_insert_rowid(), RecordNo::new)?,
        at: d.at,
        by: d.by,
        did: d.did,
        on: d.on,
        grounds: d.grounds,
        proposed_by: d.proposed_by,
        why: d.why,
    })
}

fn add_matter(tx: &Transaction, m: &NewMatter, state: MatterState) -> Result<MatterNo, Error> {
    tx.execute(
        "INSERT INTO manager_matters (manager, action, subject, why, state, decided)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            m.manager.text()?,
            m.action.as_str(),
            m.on.text()?,
            m.why.as_str(),
            state.text()?,
            decided(state)?,
        ],
    )?;
    number(tx.last_insert_rowid(), MatterNo::new)
}

/// The record that decided it, which an undoing finds its matter by.
fn decided(state: MatterState) -> Result<Option<i64>, Error> {
    match state {
        MatterState::Decided(no) => Ok(Some(sql(no.get())?)),
        _ => Ok(None),
    }
}

/// Moves `m` on, if `e` does. A record in it was made in this transaction, so
/// none is later.
fn move_on(tx: &Transaction, m: &mut Matter, e: &Event) -> Result<Option<MatterState>, Error> {
    let Some(state) = step(m, e, &[]) else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE manager_matters SET state = ?2, decided = ?3 WHERE no = ?1",
        params![sql(m.no.get())?, state.text()?, decided(state)?],
    )?;
    m.state = state;
    Ok(Some(state))
}

fn add_question(tx: &Transaction, q: &Question) -> Result<QuestionNo, Error> {
    check_question(q)?;
    tx.execute(
        "INSERT INTO manager_questions
         (about, audience, asker, ask, choices, recommend, agrees, reason, blocks, asked)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            q.about.text()?,
            q.to.text()?,
            q.from.as_ref().map(Column::text).transpose()?,
            q.ask,
            q.choices.text()?,
            place(q.recommend)?,
            q.agrees.map(place).transpose()?,
            q.reason,
            q.blocks.text()?,
            q.asked.secs(),
        ],
    )?;
    number(tx.last_insert_rowid(), QuestionNo::new)
}

fn end_question(tx: &Transaction, q: QuestionNo, at: At) -> Result<(), Error> {
    tx.execute(
        "UPDATE manager_questions SET ended = ?2 WHERE no = ?1 AND ended IS NULL",
        params![sql(q.get())?, at.secs()],
    )?;
    Ok(())
}

const RECORD: &str = "no, at, made_by, did, subject, grounds, proposed_by, why";
const MATTER: &str = "no, manager, action, subject, why, question, state";
const QUESTION: &str = "no, about, audience, asker, ask, choices, recommend, agrees, reason, blocks, asked, shown, ended";

fn record(db: &Connection, r: RecordNo) -> Result<Option<Record>, Error> {
    let of = format!("SELECT {RECORD} FROM manager_records WHERE no = ?1");
    Ok(read_all(db, &of, [sql(r.get())?], read_record)?.pop())
}

fn records(db: &Connection) -> Result<Vec<Record>, Error> {
    let all = format!("SELECT {RECORD} FROM manager_records ORDER BY no");
    read_all(db, &all, [], read_record)
}

fn records_after(db: &Connection, r: RecordNo) -> Result<Vec<Record>, Error> {
    let later = format!("SELECT {RECORD} FROM manager_records WHERE no > ?1 ORDER BY no");
    read_all(db, &later, [sql(r.get())?], read_record)
}

fn matter(db: &Connection, m: MatterNo) -> Result<Option<Matter>, Error> {
    let of = format!("SELECT {MATTER} FROM manager_matters WHERE no = ?1");
    Ok(read_all(db, &of, [sql(m.get())?], read_matter)?.pop())
}

fn question(db: &Connection, q: QuestionNo) -> Result<Option<Question>, Error> {
    let of = format!("SELECT {QUESTION} FROM manager_questions WHERE no = ?1");
    Ok(read_all(db, &of, [sql(q.get())?], read_question)?.pop())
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

fn read_record(r: &Row) -> Result<Record, Error> {
    Ok(Record {
        no: number(r.get(0)?, RecordNo::new)?,
        at: At::new(r.get(1)?),
        by: value(r, 2)?,
        did: value(r, 3)?,
        on: value(r, 4)?,
        grounds: value(r, 5)?,
        proposed_by: maybe(r, 6)?,
        why: reason(r, 7)?,
    })
}

fn read_matter(r: &Row) -> Result<Matter, Error> {
    let word: String = r.get(2)?;
    let question: Option<i64> = r.get(5)?;
    Ok(Matter {
        no: number(r.get(0)?, MatterNo::new)?,
        manager: value(r, 1)?,
        action: managers::action(&word).map_err(|e| Error::Unreadable(e.to_string()))?,
        on: value(r, 3)?,
        why: reason(r, 4)?,
        question: question.map(|q| number(q, QuestionNo::new)).transpose()?,
        state: value(r, 6)?,
    })
}

fn read_question(r: &Row) -> Result<Question, Error> {
    let agrees: Option<i64> = r.get(7)?;
    let time = |column| Ok::<_, Error>(r.get::<_, Option<i64>>(column)?.map(At::new));
    Ok(Question {
        no: number(r.get(0)?, QuestionNo::new)?,
        about: value(r, 1)?,
        to: value(r, 2)?,
        from: maybe(r, 3)?,
        ask: r.get(4)?,
        choices: value(r, 5)?,
        recommend: at_place(r.get(6)?)?,
        agrees: agrees.map(at_place).transpose()?,
        reason: r.get(8)?,
        blocks: value(r, 9)?,
        asked: At::new(r.get(10)?),
        shown: time(11)?,
        ended: time(12)?,
    })
}

fn value<T: Column>(r: &Row, column: usize) -> Result<T, Error> {
    T::read(&r.get::<_, String>(column)?)
}

fn maybe<T: Column>(r: &Row, column: usize) -> Result<Option<T>, Error> {
    let text: Option<String> = r.get(column)?;
    text.map(|t| T::read(&t)).transpose()
}

fn reason(r: &Row, column: usize) -> Result<Reason, Error> {
    let text: String = r.get(column)?;
    Reason::new(text).map_err(|e| Error::Unreadable(e.to_string()))
}

fn number<N>(n: i64, new: impl Fn(u64) -> Option<N>) -> Result<N, Error> {
    let n = u64::try_from(n).ok().and_then(new);
    n.ok_or_else(|| Error::Unreadable("a number".into()))
}

fn sql(n: u64) -> Result<i64, Error> {
    i64::try_from(n).map_err(|e| Error::Unreadable(e.to_string()))
}

fn place(n: usize) -> Result<i64, Error> {
    i64::try_from(n).map_err(|e| Error::Unreadable(e.to_string()))
}

fn at_place(n: i64) -> Result<usize, Error> {
    usize::try_from(n).map_err(|e| Error::Unreadable(e.to_string()))
}
