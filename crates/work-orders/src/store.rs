//! The store of work orders. Each write is one transaction that takes the
//! lock before it reads, so two programs never decide on the same past.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU8, NonZeroU64};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, TransactionBehavior};
use rusqlite::{named_params, params};
use serde::Serialize;
use serde_json::json;
use tehas_ports::{At, NotValid, StableId, WorkOrderId};

use crate::copy;
use crate::error::{Error, Stop};
use crate::id::{Name, Prefix, Short, new_id, secs};
use crate::remote::{HeldRef, RemoteRef, Role, Site};
use crate::rules::{OnSet, Relation, State};
use crate::schema;

/// The longest detail of a line, in bytes of JSON.
const MAX_DETAIL: usize = 16 * 1024;

/// One work order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkOrder {
    /// Its id, which programs use.
    pub id: WorkOrderId,
    /// Its short form, which people use.
    pub short: Short,
    /// Its type, by the industry's own name.
    pub type_name: String,
    /// The word its origin has for the type.
    pub type_word: Option<String>,
    /// Who set the type, when a person did.
    pub type_set_by: Option<String>,
    /// Its state.
    pub state: State,
    /// The work order above it.
    pub parent: Option<(WorkOrderId, Relation)>,
    /// When it was made.
    pub made_at: At,
}

/// The type of a work order to be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    /// The industry's name for the type.
    pub name: String,
    /// The word the outside object has for it.
    pub word: Option<String>,
}

/// What [`Store::mint`] found or made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Minted {
    /// A new work order.
    New(WorkOrder),
    /// The object belongs to a work order already.
    Known {
        /// That work order.
        work_order: WorkOrder,
        /// Another work order that holds the same object by its key alone.
        twin: Option<WorkOrderId>,
    },
}

/// A work order that was looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The work order that answers.
    pub work_order: WorkOrder,
    /// The one that was asked for, when a merge put this one in its place.
    pub redirected_from: Option<WorkOrderId>,
}

/// What adding a reference did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Linked {
    /// The work order holds one more object.
    New,
    /// It held the object already.
    Already,
}

/// What [`Store::follow`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Followed {
    /// The work order holds the new object.
    New,
    /// It held the new object already, and now knows that the two are one, or
    /// that this address is the live one.
    Changed,
    /// It knew of the move.
    Already,
}

/// What [`Store::append`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appended {
    /// The log has a new line.
    New,
    /// A line with this key was there, and stays as it is.
    Repeat {
        /// Whether it says the same of the same work order.
        same: bool,
    },
}

/// A line of a work order's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its place in the log, from 1.
    pub seq: u64,
    /// When it happened.
    pub at: At,
    /// What happened, in a word.
    pub what: String,
    /// The writer's own key for the line. None for the store's own lines.
    pub source_key: Option<String>,
    /// The rest, as JSON.
    pub detail: String,
}

/// What a read of a ticket changes, for [`Store::take`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change<'a> {
    /// What [`Store::mint`] does: the ticket has a work order, and its key,
    /// page and type.
    Ticket(&'a Typed),
    /// The state, set by this name.
    State(State, &'a str),
    /// The work order above, or none.
    Parent(Option<&'a WorkOrderId>),
}

/// What a store says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// The letters before its numbers.
    pub prefix: Prefix,
    /// The number the next work order gets.
    pub next: u64,
    /// When the store was made. Two stores of one industry differ in this.
    pub made_at: At,
    /// How many work orders are in each state that one is in.
    pub states: Vec<(State, u64)>,
}

impl About {
    /// What the store or the copy at `path` says of itself. It writes nothing
    /// and asks for no prefix.
    pub fn read(path: &Path) -> Result<About, Error> {
        let db = schema::read(path)?;
        let run = || about(&*db.unchecked_transaction()?);
        run().map_err(|e: Stop| e.at(path))
    }
}

/// The store of one industry's work orders.
pub struct Store {
    db: Connection,
    path: PathBuf,
}

impl Store {
    /// Makes a store where none is. `first` is its first number: after a
    /// store was lost, one past the highest number anybody has seen.
    pub fn create(path: &Path, prefix: &Prefix, first: NonZeroU64, at: At) -> Result<Store, Error> {
        let db = schema::create(path, prefix, first, at)?;
        let path = path.to_owned();
        Ok(Store { db, path })
    }

    /// Opens the store, and never makes one. Another prefix than the store's
    /// is taken only while it holds no work order.
    pub fn open(path: &Path, prefix: &Prefix) -> Result<Store, Error> {
        let db = schema::open(path, prefix)?;
        let path = path.to_owned();
        Ok(Store { db, path })
    }

    /// Makes a store at `to` from the copy of one, which stays as it is.
    /// `first` is the next number, one past the highest that anybody has seen,
    /// and never below the copy's own. Nothing may be at `to`, nor the files
    /// that SQLite or a restore that was cut short leaves beside it: a person
    /// moves those away first.
    pub fn restore(
        copy: &Path,
        to: &Path,
        prefix: &Prefix,
        first: NonZeroU64,
    ) -> Result<Store, Error> {
        copy::restore(copy, to, prefix, first)?;
        Store::open(to, prefix)
    }

    /// Writes the store as it is at one moment to a new file at `to`, for its
    /// user alone, and waits until the disk has it. A copy that fails can
    /// leave a file there, which is no copy.
    pub fn copy_to(&self, to: &Path) -> Result<(), Error> {
        copy::write(&self.db, to)
    }

    /// What the store says of itself.
    pub fn about(&self) -> Result<About, Error> {
        self.read(about)
    }

    /// The work order of the object `origin`: the one that holds it, or a
    /// new one. A known object takes the key, page and time of this read,
    /// unless the store has a later one, and its work order takes the type the
    /// read gave, unless a person set one.
    pub fn mint(&mut self, origin: &RemoteRef, typed: &Typed, at: At) -> Result<Minted, Error> {
        check(origin)?;
        full(&typed.name, "type")?;
        secs(at)?;
        self.write(|tx| mint(tx, origin, typed, at))
    }

    /// Makes a change that a read of the ticket `origin` at `read_at` asks
    /// for, and notes the time of the read with it. Gives the work order as it
    /// is then.
    ///
    /// It does nothing, and gives nothing, for a read older than the latest
    /// one that changed something: a list can bring an old read after a new
    /// one. A state and a parent are changed only while the ticket is the live
    /// origin, since no other object speaks for a work order.
    ///
    /// A read that finds no difference is not noted, so that it writes
    /// nothing. An old read from between the latest change and it can still
    /// change something. The next read that is as new as that one puts it
    /// right.
    pub fn take(
        &mut self,
        origin: &RemoteRef,
        change: Change<'_>,
        read_at: At,
        at: At,
    ) -> Result<Option<Minted>, Error> {
        check(origin)?;
        match change {
            Change::Ticket(typed) => full(&typed.name, "type")?,
            Change::State(_, by) => full(by, "person")?,
            Change::Parent(_) => {}
        }
        let read = secs(read_at)?;
        let at = secs(at)?;
        self.write(|tx| {
            let was = find(tx, origin)?;
            if was.as_ref().is_some_and(|was| was.taken_at > Some(read)) {
                return Ok(None);
            }
            let made = match (change, was) {
                (Change::Ticket(typed), _) => mint(tx, origin, typed, read_at)?,
                (_, Some(was)) if was.origin && was.live => {
                    let id = was.work_order;
                    match change {
                        Change::Ticket(_) => {}
                        Change::State(to, by) => set_state(tx, &id, to, by, at)?,
                        Change::Parent(Some(above)) => set_parent(tx, &id, above, at)?,
                        Change::Parent(None) => clear_parent(tx, &id, at)?,
                    }
                    Minted::Known {
                        work_order: known(tx, &id)?,
                        twin: None,
                    }
                }
                _ => return Ok(None),
            };
            if let Some(held) = find(tx, origin)? {
                tx.execute(
                    "UPDATE work_order_refs SET taken_at = ?1 WHERE id = ?2",
                    [read, held.row],
                )?;
            }
            Ok(Some(made))
        })
    }

    /// The work order that holds this object, with the object as the store
    /// has it.
    pub fn held(&self, remote: &RemoteRef) -> Result<Option<(WorkOrder, HeldRef)>, Error> {
        check(remote)?;
        self.read(|db| {
            let Some(found) = find(db, remote)? else {
                return Ok(None);
            };
            let held = db
                .prepare_cached(&format!("{HELD} WHERE r.id = ?1"))?
                .query_row([found.row], held_ref)?;
            Ok(Some((known(db, &found.work_order)?, held)))
        })
    }

    /// The work order of this name, if there is one.
    pub fn resolve(&self, name: &Name) -> Result<Option<Resolved>, Error> {
        self.read(|db| {
            let found = match name {
                Name::Id(id) => by_id(db, id)?,
                Name::Short(short) => by_short(db, short)?,
            };
            found.map(|found| end(db, found)).transpose()
        })
    }

    /// The work order that holds this object, if one does.
    pub fn holder(&self, remote: &RemoteRef) -> Result<Option<Resolved>, Error> {
        check(remote)?;
        self.read(|db| match find(db, remote)? {
            Some(held) => Ok(Some(end(db, known(db, &held.work_order)?)?)),
            None => Ok(None),
        })
    }

    /// The objects of a work order, its origin first.
    pub fn refs(&self, id: &WorkOrderId) -> Result<Vec<HeldRef>, Error> {
        self.read(|db| {
            known(db, id)?;
            all(
                db,
                &format!("{HELD} WHERE work_order = ?1 ORDER BY origin AND live DESC, id"),
                [id.as_str()],
                held_ref,
            )
        })
    }

    /// The log of a work order, oldest line first.
    pub fn log(&self, id: &WorkOrderId) -> Result<Vec<Entry>, Error> {
        self.read(|db| {
            known(db, id)?;
            all(
                db,
                "SELECT seq, at, what, source_key, detail FROM work_order_log
                 WHERE work_order = ?1 ORDER BY seq",
                [id.as_str()],
                |r| {
                    Ok(Entry {
                        seq: number(r, "seq")?,
                        at: At::new(r.get("at")?),
                        what: r.get("what")?,
                        source_key: r.get("source_key")?,
                        detail: r.get("detail")?,
                    })
                },
            )
        })
    }

    /// The types that work orders have, whatever their state.
    pub fn types_in_use(&self) -> Result<BTreeSet<String>, Error> {
        self.read(|db| {
            let types = all(db, "SELECT DISTINCT type FROM work_orders", [], |r| {
                r.get("type")
            })?;
            Ok(types.into_iter().collect())
        })
    }

    /// Adds an object to a work order. It never makes the object an origin,
    /// and never takes it from another work order. After a merge it goes to the
    /// work order that stands for this one.
    pub fn link(&mut self, id: &WorkOrderId, remote: &RemoteRef, at: At) -> Result<Linked, Error> {
        check(remote)?;
        let at = secs(at)?;
        self.write(|tx| {
            let id = &standing(tx, id)?.id;
            if let Some(held) = find(tx, remote)? {
                only_of(&held, id)?;
                refresh(tx, &held, remote, at)?;
                return Ok(Linked::Already);
            }
            let item = add_item(tx, id, false)?;
            add_ref(tx, item, remote, at, None)?;
            let detail = json!({ "object": object(remote) });
            write_line(tx, id, at, "linked", &detail)?;
            Ok(Linked::New)
        })
    }

    /// Moves a linked object to another work order, as the person `by` said,
    /// with every address it has had.
    pub fn move_ref(
        &mut self,
        remote: &RemoteRef,
        to: &WorkOrderId,
        by: &str,
        at: At,
    ) -> Result<(), Error> {
        check(remote)?;
        full(by, "person")?;
        let at = secs(at)?;
        self.write(|tx| {
            let to = &standing(tx, to)?.id;
            let held = find(tx, remote)?.ok_or_else(|| not_held(remote))?;
            let from = held.work_order;
            if from == *to {
                return Ok(());
            }
            if held.origin {
                return Err(Error::OriginStays(from).into());
            }
            tx.execute(
                "UPDATE work_order_items SET work_order = ?1 WHERE id = ?2",
                params![to.as_str(), held.item],
            )?;
            let detail = json!({
                "object": object(remote), "from": from.as_str(), "to": to.as_str(), "by": by,
            });
            write_line(tx, &from, at, "ref-moved", &detail)?;
            write_line(tx, to, at, "ref-moved", &detail)
        })
    }

    /// Says that the object `old` is `new` now, for a site that gives a moved
    /// item another id and another key. From here the two are addresses of one
    /// object, which is the origin if either was. Its live address is the one
    /// with the latest claim, whatever the order the claims come in; of two
    /// claims of the same second, the address that the store got to know last.
    /// Only the live address of the origin gives the type.
    ///
    /// Where `new` has a work order of its own nothing is joined, since only
    /// a person can say that two are one: the answer names both. After a merge
    /// the same claim is asked again.
    pub fn follow(
        &mut self,
        old: &RemoteRef,
        new: &RemoteRef,
        by: &str,
        at: At,
    ) -> Result<Followed, Error> {
        check(old)?;
        check(new)?;
        full(by, "person")?;
        let at = secs(at)?;
        self.write(|tx| {
            let from = find(tx, old)?.ok_or_else(|| not_held(old))?;
            let id = &from.work_order;
            let there = find(tx, new)?;
            if let Some(there) = there.as_ref().filter(|there| there.work_order != *id) {
                return Err(Error::Apart {
                    old: id.clone(),
                    new: there.work_order.clone(),
                }
                .into());
            }
            let (row, done) = match &there {
                None => {
                    let row = add_ref(tx, from.item, new, at, Some(at))?;
                    (row, Followed::New)
                }
                // One address is no move.
                Some(there) if there.row == from.row => return Ok(Followed::Already),
                Some(there) => {
                    one_item(tx, &from, there)?;
                    claim(tx, there.row, at)?;
                    (there.row, Followed::Changed)
                }
            };
            let live = is_live(tx, row)?;
            if there.is_some_and(|there| there.item == from.item && there.live == live) {
                return Ok(Followed::Already);
            }
            let detail = json!({
                "from": object(old), "to": object(new), "live": live, "by": by,
            });
            write_line(tx, id, at, "moved", &detail)?;
            Ok(done)
        })
    }

    /// Sets the type, as the person `by` said. No read changes it after that.
    pub fn set_type(
        &mut self,
        id: &WorkOrderId,
        type_name: &str,
        by: &str,
        at: At,
    ) -> Result<(), Error> {
        full(type_name, "type")?;
        full(by, "person")?;
        let at = secs(at)?;
        self.write(|tx| {
            let was = unmerged(tx, id)?;
            if was.type_name == type_name && was.type_set_by.is_some() {
                return Ok(());
            }
            tx.execute(
                "UPDATE work_orders SET type = ?1, type_set_by = ?2 WHERE id = ?3",
                [type_name, by, id.as_str()],
            )?;
            let detail = json!({ "from": was.type_name, "to": type_name, "by": by });
            write_line(tx, id, at, "type-set", &detail)
        })
    }

    /// Opens, closes or gives up a work order. `merged` and `split` are never
    /// set this way.
    pub fn set_state(
        &mut self,
        id: &WorkOrderId,
        to: State,
        by: &str,
        at: At,
    ) -> Result<(), Error> {
        full(by, "person")?;
        let at = secs(at)?;
        self.write(|tx| set_state(tx, id, to, by, at))
    }

    /// Makes a work order a part of `parent`. Whether the parent's type may
    /// have parts is the caller's to ask. One made by a split stays with the
    /// one it was split from.
    pub fn set_parent(
        &mut self,
        id: &WorkOrderId,
        parent: &WorkOrderId,
        at: At,
    ) -> Result<(), Error> {
        let at = secs(at)?;
        self.write(|tx| set_parent(tx, id, parent, at))
    }

    /// Takes a part off its parent. One made by a split stays with the one it
    /// was split from.
    pub fn clear_parent(&mut self, id: &WorkOrderId, at: At) -> Result<(), Error> {
        let at = secs(at)?;
        self.write(|tx| clear_parent(tx, id, at))
    }

    /// Joins `others` to `survivor`, as the person `by` said: all of them or
    /// none. Their objects and parts go to the survivor, and their ids and
    /// numbers name it from here. A survivor with no origin takes the one of
    /// the lowest number that has one. One that was joined to it before is
    /// passed over, so a caller that died after the commit asks again. The
    /// answer is the work order that stands for them all.
    pub fn merge(
        &mut self,
        survivor: &WorkOrderId,
        others: &[WorkOrderId],
        by: &str,
        at: At,
    ) -> Result<WorkOrder, Error> {
        full(by, "person")?;
        if others.is_empty() {
            return Err(Error::BadValue("list of work orders to merge"));
        }
        let at = secs(at)?;
        self.write(|tx| {
            let is = known(tx, survivor)?.state;
            let last = standing(tx, survivor)?;
            let mut left = BTreeMap::new();
            for id in others {
                if id == survivor {
                    return Err(Error::Itself(id.clone()).into());
                }
                let other = known(tx, id)?;
                if other.state.may_be_merged() {
                    left.insert(other.short.number, id);
                } else if other.state != State::Merged || standing(tx, id)?.id != last.id {
                    return Err(refused(id, other.state).into());
                }
            }
            if !left.is_empty() && !is.may_survive() {
                return Err(refused(survivor, is).into());
            }
            // Before the first change, so the order of the list says nothing.
            for id in left.values() {
                if is_above(tx, survivor, id)? || is_above(tx, id, survivor)? {
                    return Err(Error::Related(survivor.clone(), (*id).clone()).into());
                }
            }
            for id in left.into_values() {
                join(tx, survivor, id, by, at)?;
            }
            Ok(last)
        })
    }

    /// Splits an open work order in new ones, each open, with a number of its
    /// own and the type of this one. This one keeps its objects. Asked again
    /// it is refused, so no second set is made.
    pub fn split(
        &mut self,
        id: &WorkOrderId,
        parts: NonZeroU8,
        by: &str,
        at: At,
    ) -> Result<Vec<WorkOrder>, Error> {
        full(by, "person")?;
        let secs = secs(at)?;
        self.write(|tx| {
            let whole = known(tx, id)?;
            if !whole.state.may_be_split() {
                return Err(refused(id, whole.state).into());
            }
            let typed = Typed {
                name: whole.type_name,
                word: None,
            };
            let mut made = Vec::new();
            for _ in 0..parts.get() {
                let part = number_one(tx, &typed, Some((id, Relation::SplitFrom)), at)?;
                let detail = json!({ "type": typed.name, "from": id.as_str(), "by": by });
                write_line(tx, &part, secs, "split-from", &detail)?;
                made.push(known(tx, &part)?);
            }
            tx.execute(
                "UPDATE work_orders SET state = 'split' WHERE id = ?1",
                [id.as_str()],
            )?;
            let ids: Vec<&str> = made.iter().map(|part| part.id.as_str()).collect();
            let detail = json!({ "parts": ids, "by": by });
            write_line(tx, id, secs, "split", &detail)?;
            Ok(made)
        })
    }

    /// Adds a line to a work order's log. `source_key` is the writer's own
    /// name for what happened, the same each time it tells of it: a writer
    /// that died after the commit asks again, and nothing is written twice.
    /// After a merge the line goes to the work order that stands for this one.
    pub fn append<D: Serialize>(
        &mut self,
        id: &WorkOrderId,
        source_key: &str,
        what: &str,
        detail: &D,
        at: At,
    ) -> Result<Appended, Error> {
        full(source_key, "source key")?;
        full(what, "word for what happened")?;
        let at = secs(at)?;
        let detail = serde_json::to_string(detail)
            .ok()
            .filter(|text| text.len() <= MAX_DETAIL)
            .ok_or(Error::BadValue("detail"))?;
        self.write(|tx| {
            let id = &standing(tx, id)?.id;
            let there = tx
                .prepare_cached(
                    "SELECT work_order, what = ?2 AND detail = ?3 AS same
                     FROM work_order_log WHERE source_key = ?1",
                )?
                .query_row([source_key, what, &detail], |r| {
                    Ok((self::id(r, "work_order")?, r.get::<_, bool>("same")?))
                })
                .optional()?;
            if let Some((of, same)) = there {
                // A line stays where it was written, also after a merge.
                let same = same && standing(tx, &of)?.id == *id;
                return Ok(Appended::Repeat { same });
            }
            add_line(tx, id, at, what, Some(source_key), &detail)?;
            Ok(Appended::New)
        })
    }

    /// Runs `work` in one transaction that holds the lock from its start: a
    /// transaction that reads first and asks for the lock later decides on
    /// what another writer has changed since.
    fn write<T>(
        &mut self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, Stop>,
    ) -> Result<T, Error> {
        let Store { db, path } = self;
        let run = || {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let done = work(&tx)?;
            tx.commit()?;
            Ok(done)
        };
        run().map_err(|e: Stop| e.at(path))
    }

    /// Runs `work` on the store as it is at one moment.
    fn read<T>(&self, work: impl FnOnce(&Connection) -> Result<T, Stop>) -> Result<T, Error> {
        let run = || work(&*self.db.unchecked_transaction()?);
        run().map_err(|e: Stop| e.at(&self.path))
    }
}

fn about(db: &Connection) -> Result<About, Stop> {
    let made_at = db.query_row("SELECT made_at FROM work_order_store", [], |r| r.get(0))?;
    Ok(About {
        prefix: schema::prefix(db)?,
        next: schema::next_short(db)?.get(),
        made_at: At::new(made_at),
        states: all(
            db,
            "SELECT state, count(*) AS n FROM work_orders GROUP BY state ORDER BY state",
            [],
            |r| Ok((word(r, "state")?, number(r, "n")?)),
        )?,
    })
}

/// `text`, which may not be empty; `what` names it.
fn full(text: &str, what: &'static str) -> Result<(), Error> {
    if text.is_empty() {
        return Err(Error::BadValue(what));
    }
    Ok(())
}

fn check(remote: &RemoteRef) -> Result<(), Error> {
    full(&remote.system, "system")?;
    full(&remote.display_key, "display key")
}

/// The work order that stands for this one after every merge. `UNION` keeps
/// each once, so a loop in a damaged file ends, and is an error.
fn end(db: &Connection, asked: WorkOrder) -> Result<Resolved, Stop> {
    if asked.state != State::Merged {
        return Ok(Resolved {
            work_order: asked,
            redirected_from: None,
        });
    }
    let last = db
        .prepare_cached(
            "WITH RECURSIVE went (id) AS (
               SELECT ?1
               UNION SELECT o.merged_into FROM went JOIN work_orders o ON o.id = went.id
               WHERE o.merged_into IS NOT NULL)
             SELECT o.id FROM went JOIN work_orders o ON o.id = went.id
             WHERE o.merged_into IS NULL",
        )?
        .query_row([asked.id.as_str()], |r| id(r, "id"))
        .optional()?
        .ok_or_else(|| Error::Damaged(asked.id.clone()))?;
    Ok(Resolved {
        work_order: known(db, &last)?,
        redirected_from: Some(asked.id),
    })
}

/// The work order that stands for the one with this id.
fn standing(db: &Connection, id: &WorkOrderId) -> Result<WorkOrder, Stop> {
    Ok(end(db, known(db, id)?)?.work_order)
}

/// The work order with this id, which a merge has not ended.
fn unmerged(db: &Connection, id: &WorkOrderId) -> Result<WorkOrder, Stop> {
    let found = known(db, id)?;
    match found.state {
        is @ State::Merged => Err(refused(id, is).into()),
        _ => Ok(found),
    }
}

fn refused(id: &WorkOrderId, is: State) -> Error {
    Error::State { id: id.clone(), is }
}

fn not_held(remote: &RemoteRef) -> Error {
    Error::NotHeld {
        display_key: remote.display_key.clone(),
    }
}

/// Refuses an object that another work order than `id` holds.
fn only_of(held: &Held, id: &WorkOrderId) -> Result<(), Error> {
    if held.work_order == *id {
        return Ok(());
    }
    Err(Error::HeldBy {
        holder: held.work_order.clone(),
    })
}

/// An object, for a line of the log.
#[derive(Serialize)]
struct Object<'a> {
    system: &'a str,
    site: &'a str,
    kind: &'a str,
    stable_id: Option<&'a str>,
    display_key: &'a str,
}

fn object(remote: &RemoteRef) -> Object<'_> {
    Object {
        system: &remote.system,
        site: remote.site.as_str(),
        kind: remote.kind.as_str(),
        stable_id: remote.stable_id.as_ref().map(StableId::as_str),
        display_key: &remote.display_key,
    }
}

/// A reference as the store has it.
struct Held {
    row: i64,
    item: i64,
    work_order: WorkOrderId,
    /// Whether its item is the origin, at this address or another.
    origin: bool,
    live: bool,
    stable: bool,
    display_key: String,
    url: Option<String>,
    verified_at: i64,
    taken_at: Option<i64>,
}

/// Each address with its item. A claim of no time comes last, and the row's
/// number decides between equal times.
const HELD: &str =
    "SELECT r.id AS id, item, work_order, origin, system, site, kind, stable_id, stable,
      display_key, url, verified_at, taken_at,
      r.id = (SELECT o.id FROM work_order_refs o WHERE o.item = r.item
              ORDER BY o.claimed_at DESC, o.id DESC LIMIT 1) AS live
    FROM work_order_refs r JOIN work_order_items i ON i.id = r.item";

fn held(r: &Row<'_>) -> rusqlite::Result<Held> {
    Ok(Held {
        row: r.get("id")?,
        item: r.get("item")?,
        work_order: id(r, "work_order")?,
        origin: r.get("origin")?,
        live: r.get("live")?,
        stable: r.get("stable")?,
        display_key: r.get("display_key")?,
        url: r.get("url")?,
        verified_at: r.get("verified_at")?,
        taken_at: r.get("taken_at")?,
    })
}

/// The reference to this object, if a work order holds it. The site's own id
/// decides. A row kept by its key alone answers for an object with the same
/// key, and a read that has no id asks by the key.
fn find(db: &Connection, remote: &RemoteRef) -> Result<Option<Held>, Stop> {
    let site = (&remote.system, remote.site.as_str());
    let of_site = "system = ?1 AND site = ?2";
    let key = &remote.display_key;
    if let Some(stable) = &remote.stable_id {
        let one = |stable: bool, id: &str| {
            let sql = format!("{HELD} WHERE {of_site} AND stable = ?3 AND stable_id = ?4");
            db.prepare_cached(&sql)?
                .query_row(params![site.0, site.1, stable, id], held)
                .optional()
        };
        return Ok(match one(true, stable.as_str())? {
            Some(found) => Some(found),
            None => one(false, key)?,
        });
    }
    let sql = format!("{HELD} WHERE {of_site} AND display_key = ?3 ORDER BY stable DESC, id");
    let mut rows = all(db, &sql, params![site.0, site.1, key], held)?;
    // Two objects of one work order have one answer. Two work orders do not:
    // one of the keys is stale, and which one is not known here.
    if rows.windows(2).any(|w| w[0].work_order != w[1].work_order) {
        return Err(ambiguous(
            key,
            rows.into_iter().map(|r| r.work_order).collect(),
        ));
    }
    if rows.is_empty() {
        let left = left_behind(db, remote)?;
        if !left.is_empty() {
            let standing = |id| Ok(standing(db, id)?.id);
            let left: Result<_, Stop> = left.iter().map(standing).collect();
            return Err(ambiguous(key, left?));
        }
    }
    rows.truncate(1);
    Ok(rows.pop())
}

/// `work_orders` in order and each once.
fn ambiguous(key: &str, mut work_orders: Vec<WorkOrderId>) -> Stop {
    work_orders.sort();
    work_orders.dedup();
    let display_key = key.to_owned();
    Stop::Answer(Error::Ambiguous {
        display_key,
        work_orders,
    })
}

/// The work orders of the objects that had this key and have another now.
/// The key may still be used for one of them, or for a new object in a
/// project that took the old name.
fn left_behind(db: &Connection, remote: &RemoteRef) -> Result<Vec<WorkOrderId>, Stop> {
    all(
        db,
        "SELECT work_order FROM work_order_log
         WHERE what = 'key-changed' AND source_key IS NULL
           AND json_extract(detail, '$.system') = ?1 AND json_extract(detail, '$.site') = ?2
           AND json_extract(detail, '$.from') = ?3",
        [&remote.system, remote.site.as_str(), &remote.display_key],
        |r| id(r, "work_order"),
    )
}

/// Brings a reference up to this read of its object, and says its key then.
/// An older read adds the site's id when the store has none, and changes
/// nothing else.
fn refresh(tx: &Transaction<'_>, held: &Held, read: &RemoteRef, at: i64) -> Result<String, Stop> {
    let later = at >= held.verified_at;
    let gained = read.stable_id.as_ref().filter(|_| !held.stable);
    if !later && gained.is_none() {
        return Ok(held.display_key.clone());
    }
    let key = if later {
        &read.display_key
    } else {
        &held.display_key
    };
    // A read that gave no page takes none away, but the page of an old key is
    // not the page of a new one.
    let url = match &read.url {
        Some(url) if later => Some(url),
        _ => held.url.as_ref().filter(|_| *key == held.display_key),
    };
    tx.execute(
        "UPDATE work_order_refs SET display_key = :key, url = :url,
           verified_at = MAX(verified_at, :at), stable = stable OR :stable IS NOT NULL,
           stable_id = COALESCE(:stable, stable_id)
         WHERE id = :row",
        named_params! {
            ":key": key,
            ":url": url,
            ":at": at,
            ":stable": gained.map(StableId::as_str),
            ":row": held.row,
        },
    )?;
    if *key != held.display_key {
        let detail = json!({
            "system": read.system, "site": read.site.as_str(), "from": held.display_key, "to": key,
        });
        write_line(tx, &held.work_order, at, "key-changed", &detail)?;
    }
    if let Some(stable) = gained {
        let detail = json!({
            "system": read.system, "site": read.site.as_str(), "display_key": key,
            "stable_id": stable.as_str(),
        });
        write_line(tx, &held.work_order, at, "id-learned", &detail)?;
    }
    Ok(key.clone())
}

/// Another work order than `but` that holds `key` by the key alone. It is
/// named and left: whether the two are one is a person's word.
fn twin(
    db: &Connection,
    remote: &RemoteRef,
    key: &str,
    but: &WorkOrderId,
) -> Result<Option<WorkOrderId>, Stop> {
    let found = db
        .prepare_cached(
            "SELECT work_order FROM work_order_refs r JOIN work_order_items i ON i.id = r.item
             WHERE system = ?1 AND site = ?2 AND stable = 0 AND stable_id = ?3
               AND work_order <> ?4",
        )?
        .query_row(
            [&remote.system, remote.site.as_str(), key, but.as_str()],
            |r| id(r, "work_order"),
        )
        .optional()?;
    Ok(found)
}

/// Finds or makes the work order of `origin`, by a read of it at `at`.
fn mint(tx: &Transaction<'_>, origin: &RemoteRef, typed: &Typed, at: At) -> Result<Minted, Stop> {
    let Some(held) = find(tx, origin)? else {
        return Ok(Minted::New(make(tx, origin, typed, at)?));
    };
    let at = at.secs();
    let key = refresh(tx, &held, origin, at)?;
    if held.origin && held.live && at >= held.verified_at {
        retype(tx, &held.work_order, typed, at)?;
    }
    Ok(Minted::Known {
        twin: twin(tx, origin, &key, &held.work_order)?,
        work_order: known(tx, &held.work_order)?,
    })
}

fn set_state(
    tx: &Transaction<'_>,
    id: &WorkOrderId,
    to: State,
    by: &str,
    at: i64,
) -> Result<(), Stop> {
    let is = known(tx, id)?.state;
    match is.on_set(to) {
        OnSet::Stays => return Ok(()),
        OnSet::Refused => return Err(refused(id, is).into()),
        OnSet::Changes => {}
    }
    tx.execute(
        "UPDATE work_orders SET state = ?1 WHERE id = ?2",
        [to.as_str(), id.as_str()],
    )?;
    let detail = json!({ "from": is.as_str(), "to": to.as_str(), "by": by });
    write_line(tx, id, at, "state-set", &detail)
}

fn set_parent(
    tx: &Transaction<'_>,
    id: &WorkOrderId,
    parent: &WorkOrderId,
    at: i64,
) -> Result<(), Stop> {
    let was = unmerged(tx, id)?.parent;
    let parent = &standing(tx, parent)?.id;
    if id == parent {
        return Err(Error::Itself(id.clone()).into());
    }
    match &was {
        Some((of, Relation::SplitFrom)) => {
            return Err(Error::Related(id.clone(), of.clone()).into());
        }
        Some((of, Relation::PartOf)) if of == parent => return Ok(()),
        _ => {}
    }
    if is_above(tx, id, parent)? {
        return Err(Error::Related(id.clone(), parent.clone()).into());
    }
    tx.execute(
        "UPDATE work_orders SET parent = ?1, parent_rel = ?2 WHERE id = ?3",
        [parent.as_str(), Relation::PartOf.as_str(), id.as_str()],
    )?;
    let from = was.as_ref().map(|(of, _)| of.as_str());
    let detail = json!({ "from": from, "to": parent.as_str() });
    write_line(tx, id, at, "parent-set", &detail)
}

fn clear_parent(tx: &Transaction<'_>, id: &WorkOrderId, at: i64) -> Result<(), Stop> {
    let (from, relation) = match unmerged(tx, id)?.parent {
        Some(parent) => parent,
        None => return Ok(()),
    };
    if relation == Relation::SplitFrom {
        return Err(Error::Related(id.clone(), from).into());
    }
    tx.execute(
        "UPDATE work_orders SET parent = NULL, parent_rel = NULL WHERE id = ?1",
        [id.as_str()],
    )?;
    let detail = json!({ "from": from.as_str() });
    write_line(tx, id, at, "parent-cleared", &detail)
}

/// A new work order for `origin`.
fn make(
    tx: &Transaction<'_>,
    origin: &RemoteRef,
    typed: &Typed,
    at: At,
) -> Result<WorkOrder, Stop> {
    let id = number_one(tx, typed, None, at)?;
    let at = at.secs();
    let item = add_item(tx, &id, true)?;
    add_ref(tx, item, origin, at, None)?;
    let detail = json!({ "type": typed.name, "word": typed.word, "origin": object(origin) });
    write_line(tx, &id, at, "minted", &detail)?;
    known(tx, &id)
}

/// A new open work order with the next number, and nothing else yet.
fn number_one(
    tx: &Transaction<'_>,
    typed: &Typed,
    parent: Option<(&WorkOrderId, Relation)>,
    at: At,
) -> Result<WorkOrderId, Stop> {
    let mut random = [0; 10];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| Error::NoRandom)?;
    let id = new_id(at, random)?;
    let short: i64 = tx.query_row("SELECT next_short FROM work_order_store", [], |r| r.get(0))?;
    // One number is left out at the end, since SQLite would go on in floats.
    let next = short
        .checked_add(1)
        .ok_or(Error::BadValue("next number: none is left"))?;
    tx.execute("UPDATE work_order_store SET next_short = ?1", [next])?;
    tx.execute(
        "INSERT INTO work_orders (id, short, type, type_word, state, parent, parent_rel, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id.as_str(),
            short,
            typed.name,
            typed.word,
            State::Open.as_str(),
            parent.map(|(of, _)| of.as_str()),
            parent.map(|(_, relation)| relation.as_str()),
            at.secs()
        ],
    )?;
    Ok(id)
}

/// Joins `other` to `survivor`. Every check is done.
fn join(
    tx: &Transaction<'_>,
    survivor: &WorkOrderId,
    other: &WorkOrderId,
    by: &str,
    at: i64,
) -> Result<(), Stop> {
    let origin_of = |id: &WorkOrderId| {
        let sql = format!("{HELD} WHERE work_order = ?1 AND origin AND live");
        all(tx, &sql, [id.as_str()], held_ref)
    };
    let origin = origin_of(other)?;
    let taken = !origin.is_empty() && origin_of(survivor)?.is_empty();
    let both = [survivor.as_str(), other.as_str()];
    tx.execute(
        "UPDATE work_order_items SET work_order = ?1, origin = origin AND ?3 WHERE work_order = ?2",
        params![both[0], both[1], taken],
    )?;
    tx.execute("UPDATE work_orders SET parent = ?1 WHERE parent = ?2", both)?;
    tx.execute(
        "UPDATE work_orders SET state = 'merged', merged_into = ?1 WHERE id = ?2",
        both,
    )?;
    let detail = json!({
        "from": other.as_str(), "into": survivor.as_str(),
        "origin": origin.first().map(|held| object(&held.remote)), "origin_taken": taken, "by": by,
    });
    write_line(tx, other, at, "merged", &detail)?;
    write_line(tx, survivor, at, "merged", &detail)
}

/// A new item of a work order, which has no address yet.
fn add_item(tx: &Transaction<'_>, id: &WorkOrderId, origin: bool) -> Result<i64, Stop> {
    tx.execute(
        "INSERT INTO work_order_items (work_order, origin) VALUES (?1, ?2)",
        params![id.as_str(), origin],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Gives an item an address that none has, and says its row.
fn add_ref(
    tx: &Transaction<'_>,
    item: i64,
    remote: &RemoteRef,
    at: i64,
    claimed_at: Option<i64>,
) -> Result<i64, Stop> {
    let stable = remote.stable_id.as_ref().map(StableId::as_str);
    tx.execute(
        "INSERT INTO work_order_refs
           (item, system, site, kind, stable_id, stable, display_key, url, verified_at, claimed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            item,
            remote.system,
            remote.site.as_str(),
            remote.kind.as_str(),
            stable.unwrap_or(&remote.display_key),
            stable.is_some(),
            remote.display_key,
            remote.url,
            at,
            claimed_at,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Makes the items of two references of one work order one, which is the
/// origin if either was.
fn one_item(tx: &Transaction<'_>, a: &Held, b: &Held) -> Result<(), Stop> {
    if a.item == b.item {
        return Ok(());
    }
    let (stays, goes) = if b.origin { (b, a) } else { (a, b) };
    tx.execute(
        "UPDATE work_order_refs SET item = ?1 WHERE item = ?2",
        [stays.item, goes.item],
    )?;
    tx.execute("DELETE FROM work_order_items WHERE id = ?1", [goes.item])?;
    Ok(())
}

/// Notes that an item was said to be at this address. The latest time stays.
fn claim(tx: &Transaction<'_>, row: i64, at: i64) -> Result<(), Stop> {
    tx.execute(
        "UPDATE work_order_refs SET claimed_at = MAX(COALESCE(claimed_at, ?1), ?1) WHERE id = ?2",
        [at, row],
    )?;
    Ok(())
}

fn is_live(tx: &Transaction<'_>, row: i64) -> Result<bool, Stop> {
    let sql = format!("{HELD} WHERE r.id = ?1");
    Ok(tx
        .prepare_cached(&sql)?
        .query_row([row], |r| r.get("live"))?)
}

/// Takes the type a read of the origin gave. A type that a person set stays,
/// and only the site's word is kept beside it. A read with no word may not
/// have asked for one, so it changes nothing where the store has a word.
fn retype(tx: &Transaction<'_>, id: &WorkOrderId, read: &Typed, at: i64) -> Result<(), Stop> {
    let was = known(tx, id)?;
    if read.word.is_none() && was.type_word.is_some() {
        return Ok(());
    }
    let name = match was.type_set_by {
        Some(_) => &was.type_name,
        None => &read.name,
    };
    if *name == was.type_name && read.word == was.type_word {
        return Ok(());
    }
    tx.execute(
        "UPDATE work_orders SET type = ?1, type_word = ?2 WHERE id = ?3",
        params![name, read.word, id.as_str()],
    )?;
    let detail = json!({
        "from": was.type_name, "to": name, "from_word": was.type_word, "to_word": read.word,
    });
    write_line(tx, id, at, "type-read", &detail)
}

/// Whether `above` is somewhere above `id`. `UNION` keeps each work order
/// once, so a loop in a damaged file ends too.
fn is_above(db: &Connection, above: &WorkOrderId, id: &WorkOrderId) -> Result<bool, Stop> {
    Ok(db
        .prepare_cached(
            "WITH RECURSIVE up (id) AS (
               SELECT parent FROM work_orders WHERE id = ?1
               UNION SELECT o.parent FROM up JOIN work_orders o ON o.id = up.id)
             SELECT 1 FROM up WHERE id = ?2",
        )?
        .exists([id.as_str(), above.as_str()])?)
}

/// Adds a line of the store's own to a work order's log.
fn write_line(
    tx: &Transaction<'_>,
    id: &WorkOrderId,
    at: i64,
    what: &str,
    detail: &impl Serialize,
) -> Result<(), Stop> {
    let detail = serde_json::to_string(detail).map_err(|_| Error::BadValue("detail"))?;
    add_line(tx, id, at, what, None, &detail)
}

fn add_line(
    tx: &Transaction<'_>,
    id: &WorkOrderId,
    at: i64,
    what: &str,
    source_key: Option<&str>,
    detail: &str,
) -> Result<(), Stop> {
    tx.prepare_cached(
        "INSERT INTO work_order_log (work_order, seq, at, what, source_key, detail)
         SELECT ?1, COALESCE(MAX(seq), 0) + 1, ?2, ?3, ?4, ?5
         FROM work_order_log WHERE work_order = ?1",
    )?
    .execute(params![id.as_str(), at, what, source_key, detail])?;
    Ok(())
}

const WORK_ORDER: &str = "SELECT o.id, short, type, type_word, type_set_by, state, parent,
      parent_rel, o.made_at, prefix
    FROM work_orders o, work_order_store s";

fn work_order(r: &Row<'_>) -> rusqlite::Result<WorkOrder> {
    let parent = match r.get_ref("parent")? {
        rusqlite::types::ValueRef::Null => None,
        _ => Some((id(r, "parent")?, word(r, "parent_rel")?)),
    };
    let prefix: String = r.get("prefix")?;
    Ok(WorkOrder {
        id: id(r, "id")?,
        short: Short {
            prefix: Prefix::new(&prefix).map_err(|e| unreadable(r, "prefix", e))?,
            number: number(r, "short")?,
        },
        type_name: r.get("type")?,
        type_word: r.get("type_word")?,
        type_set_by: r.get("type_set_by")?,
        state: word(r, "state")?,
        parent,
        made_at: At::new(r.get("made_at")?),
    })
}

fn by_id(db: &Connection, id: &WorkOrderId) -> Result<Option<WorkOrder>, Stop> {
    Ok(db
        .prepare_cached(&format!("{WORK_ORDER} WHERE o.id = ?1"))?
        .query_row([id.as_str()], work_order)
        .optional()?)
}

/// Nothing for another industry's letters.
fn by_short(db: &Connection, short: &Short) -> Result<Option<WorkOrder>, Stop> {
    let Ok(number) = i64::try_from(short.number) else {
        return Ok(None);
    };
    Ok(db
        .prepare_cached(&format!("{WORK_ORDER} WHERE short = ?1 AND prefix = ?2"))?
        .query_row(params![number, short.prefix.as_str()], work_order)
        .optional()?)
}

/// The work order with this id, which must be there.
fn known(db: &Connection, id: &WorkOrderId) -> Result<WorkOrder, Stop> {
    by_id(db, id)?.ok_or_else(|| Error::Unknown(id.clone()).into())
}

fn held_ref(r: &Row<'_>) -> rusqlite::Result<HeldRef> {
    let stable_id = if r.get("stable")? {
        let text: String = r.get("stable_id")?;
        Some(StableId::new(text).map_err(|e| unreadable(r, "stable_id", e))?)
    } else {
        None
    };
    let live = r.get("live")?;
    Ok(HeldRef {
        remote: RemoteRef {
            system: r.get("system")?,
            site: site(r)?,
            kind: word(r, "kind")?,
            stable_id,
            display_key: r.get("display_key")?,
            url: r.get("url")?,
        },
        role: if live && r.get("origin")? {
            Role::Origin
        } else {
            Role::Linked
        },
        live,
        verified_at: At::new(r.get("verified_at")?),
        taken_at: r.get::<_, Option<i64>>("taken_at")?.map(At::new),
    })
}

fn all<T>(
    db: &Connection,
    sql: &str,
    params: impl Params,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, Stop> {
    let mut query = db.prepare_cached(sql)?;
    let rows = query.query_map(params, read)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A value that the store's own tables would not have taken.
fn unreadable(r: &Row<'_>, column: &str, e: NotValid) -> rusqlite::Error {
    let at = r.as_ref().column_index(column).unwrap_or_default();
    rusqlite::Error::FromSqlConversionFailure(at, Type::Text, Box::new(e))
}

fn word<T: FromStr<Err = NotValid>>(r: &Row<'_>, column: &str) -> rusqlite::Result<T> {
    let text: String = r.get(column)?;
    text.parse().map_err(|e| unreadable(r, column, e))
}

fn id(r: &Row<'_>, column: &str) -> rusqlite::Result<WorkOrderId> {
    let text: String = r.get(column)?;
    WorkOrderId::new(text).map_err(|e| unreadable(r, column, e))
}

fn site(r: &Row<'_>) -> rusqlite::Result<Site> {
    let text: String = r.get("site")?;
    Site::new(&text).map_err(|e| unreadable(r, "site", e))
}

fn number(r: &Row<'_>, column: &str) -> rusqlite::Result<u64> {
    Ok(r.get::<_, i64>(column)?.unsigned_abs())
}
