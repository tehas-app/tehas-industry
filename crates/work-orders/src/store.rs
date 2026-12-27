//! The store of work orders. Each write is one transaction that takes the
//! lock before it reads, so two programs never decide on the same past.

use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, TransactionBehavior};
use rusqlite::{named_params, params};
use serde_json::json;
use tehas_ports::{At, NotValid, StableId, WorkOrderId};

use crate::error::{Error, Stop};
use crate::id::{Name, Prefix, Short, new_id, secs};
use crate::remote::{HeldRef, RemoteRef, Role, Site};
use crate::rules::{Relation, State};
use crate::schema;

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

    /// The work order of the object `origin`: the one that holds it, or a
    /// new one. A known object takes the key, page and time of this read,
    /// unless the store has a later one.
    pub fn mint(&mut self, origin: &RemoteRef, typed: &Typed, at: At) -> Result<Minted, Error> {
        check(origin)?;
        full(&typed.name, "type")?;
        let secs = secs(at)?;
        self.write(|tx| {
            let Some(held) = find(tx, origin)? else {
                return Ok(Minted::New(make(tx, origin, typed, at)?));
            };
            let key = refresh(tx, &held, origin, secs)?;
            Ok(Minted::Known {
                twin: twin(tx, origin, &key, &held.work_order)?,
                work_order: known(tx, &held.work_order)?,
            })
        })
    }

    /// The work order of this name, if there is one.
    pub fn resolve(&self, name: &Name) -> Result<Option<Resolved>, Error> {
        self.read(|db| {
            let found = match name {
                Name::Id(id) => by_id(db, id)?,
                Name::Short(short) => by_short(db, short)?,
            };
            Ok(found.map(as_asked))
        })
    }

    /// The work order that holds this object, if one does.
    pub fn holder(&self, remote: &RemoteRef) -> Result<Option<Resolved>, Error> {
        check(remote)?;
        self.read(|db| match find(db, remote)? {
            Some(held) => Ok(Some(as_asked(known(db, &held.work_order)?))),
            None => Ok(None),
        })
    }

    /// The objects of a work order, its origin first.
    pub fn refs(&self, id: &WorkOrderId) -> Result<Vec<HeldRef>, Error> {
        self.read(|db| {
            known(db, id)?;
            all(
                db,
                "SELECT role AS held_as, system, site, kind, stable_id, stable, display_key, url, verified_at
                 FROM work_order_refs WHERE work_order = ?1 ORDER BY role = 'origin' DESC, id",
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

fn as_asked(work_order: WorkOrder) -> Resolved {
    Resolved {
        work_order,
        redirected_from: None,
    }
}

/// A reference as the store has it.
struct Held {
    row: i64,
    work_order: WorkOrderId,
    stable: bool,
    display_key: String,
    url: Option<String>,
    verified_at: i64,
}

const HELD: &str = "SELECT id, work_order, stable, display_key, url, verified_at
    FROM work_order_refs WHERE system = ?1 AND site = ?2";

fn held(r: &Row<'_>) -> rusqlite::Result<Held> {
    Ok(Held {
        row: r.get("id")?,
        work_order: id(r, "work_order")?,
        stable: r.get("stable")?,
        display_key: r.get("display_key")?,
        url: r.get("url")?,
        verified_at: r.get("verified_at")?,
    })
}

/// The reference to this object, if a work order holds it. The site's own id
/// decides. A row kept by its key alone answers for an object with the same
/// key, and a read that has no id asks by the key.
fn find(db: &Connection, remote: &RemoteRef) -> Result<Option<Held>, Stop> {
    let site = (&remote.system, remote.site.as_str());
    let key = &remote.display_key;
    if let Some(stable) = &remote.stable_id {
        let one = |stable: bool, id: &str| {
            let sql = format!("{HELD} AND stable = ?3 AND stable_id = ?4");
            db.prepare_cached(&sql)?
                .query_row(params![site.0, site.1, stable, id], held)
                .optional()
        };
        return Ok(match one(true, stable.as_str())? {
            Some(found) => Some(found),
            None => one(false, key)?,
        });
    }
    let sql = format!("{HELD} AND display_key = ?3 ORDER BY stable DESC, id");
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
            return Err(ambiguous(key, left));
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
        write_line(tx, &held.work_order, at, "key-changed", &detail.to_string())?;
    }
    if let Some(stable) = gained {
        let detail = json!({
            "system": read.system, "site": read.site.as_str(), "display_key": key,
            "stable_id": stable.as_str(),
        });
        write_line(tx, &held.work_order, at, "id-learned", &detail.to_string())?;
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
            "SELECT work_order FROM work_order_refs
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

/// A new work order for `origin`, with the next number.
fn make(
    tx: &Transaction<'_>,
    origin: &RemoteRef,
    typed: &Typed,
    at: At,
) -> Result<WorkOrder, Stop> {
    let mut random = [0; 10];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| Error::NoRandom)?;
    let id = new_id(at, random)?;
    let at = at.secs();
    let short: i64 = tx.query_row("SELECT next_short FROM work_order_store", [], |r| r.get(0))?;
    // One number is left out at the end, since SQLite would go on in floats.
    let next = short
        .checked_add(1)
        .ok_or(Error::BadValue("next number: none is left"))?;
    tx.execute("UPDATE work_order_store SET next_short = ?1", [next])?;
    tx.execute(
        "INSERT INTO work_orders (id, short, type, type_word, state, made_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id.as_str(),
            short,
            typed.name,
            typed.word,
            State::Open.as_str(),
            at
        ],
    )?;
    let stable = origin.stable_id.as_ref().map(StableId::as_str);
    tx.execute(
        "INSERT INTO work_order_refs
           (work_order, role, system, site, kind, stable_id, stable, display_key, url, verified_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id.as_str(),
            Role::Origin.as_str(),
            origin.system,
            origin.site.as_str(),
            origin.kind.as_str(),
            stable.unwrap_or(&origin.display_key),
            stable.is_some(),
            origin.display_key,
            origin.url,
            at,
        ],
    )?;
    let detail = json!({
        "type": typed.name,
        "word": typed.word,
        "origin": {
            "system": origin.system, "site": origin.site.as_str(), "kind": origin.kind.as_str(),
            "stable_id": stable, "display_key": origin.display_key,
        },
    });
    write_line(tx, &id, at, "minted", &detail.to_string())?;
    known(tx, &id)
}

/// Adds a line of the store's own to a work order's log.
fn write_line(
    tx: &Transaction<'_>,
    id: &WorkOrderId,
    at: i64,
    what: &str,
    detail: &str,
) -> Result<(), Stop> {
    tx.prepare_cached(
        "INSERT INTO work_order_log (work_order, seq, at, what, detail)
         SELECT ?1, COALESCE(MAX(seq), 0) + 1, ?2, ?3, ?4
         FROM work_order_log WHERE work_order = ?1",
    )?
    .execute(params![id.as_str(), at, what, detail])?;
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
    Ok(HeldRef {
        remote: RemoteRef {
            system: r.get("system")?,
            site: site(r)?,
            kind: word(r, "kind")?,
            stable_id,
            display_key: r.get("display_key")?,
            url: r.get("url")?,
        },
        role: word(r, "held_as")?,
        verified_at: At::new(r.get("verified_at")?),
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
