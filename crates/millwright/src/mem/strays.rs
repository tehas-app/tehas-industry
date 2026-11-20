//! Rows of this factory stamped with another industry's name (#1346).
//!
//! Every read of the memory filters on `MW_INDUSTRY` and `MW_FACTORY`. A row
//! a seat wrote under another industry name, before its settings named this
//! one, is in the file and matches no read: `case open` printed nothing, exit
//! 0, while 32 cases waited, and `ask open` hid an owner's ask. An empty read
//! is not an empty queue when the factory has rows under another name, so
//! the reads that a pass acts on say so and exit 1, a read that failed. The
//! rows move here with `adopt`, once a person has said they are this
//! factory's: a name is never rewritten on a guess.

use rusqlite::{Connection, params};

use super::{Settings, Stop, rows};

/// One read whose rows can be stamped with another industry name: its table,
/// what it reads of it beside the factory, and what it calls a row.
pub struct Read {
    pub table: &'static str,
    pub test: &'static str,
    pub rows: &'static str,
}

pub const CASES: Read = Read {
    table: "cases",
    test: "outcome = 'pending' AND factory = ?2",
    rows: "pending cases",
};

pub const ASKS: Read = Read {
    table: "asks",
    test: "answer IS NULL AND factory = ?2",
    rows: "unanswered asks",
};

/// A hold covers a factory by its target, or was written from it.
pub const HOLDS: Read = Read {
    table: "holds",
    test: "lifted_at IS NULL AND (factory = ?2 OR target = ?2)",
    rows: "live holds",
};

/// The other industry names the rows of `read` carry, each with its count,
/// most first.
pub fn under_other_names(
    db: &Connection,
    s: &Settings,
    read: &Read,
) -> Result<Vec<(String, i64)>, Stop> {
    let found = rows(
        db,
        &format!(
            "SELECT industry, count(*) FROM {} WHERE industry != ?1 AND {}
             GROUP BY industry ORDER BY count(*) DESC, industry",
            read.table, read.test
        ),
        params![s.industry, s.factory],
    )?;
    Ok(found
        .into_iter()
        .filter_map(|r| match &r[..] {
            [name, n] => Some((name.clone(), n.parse().unwrap_or(0))),
            _ => None,
        })
        .collect())
}

/// `out`, the read's own answer, or the stop that says what it left unread.
/// The answer is still printed: the rows it read are true, only not all.
pub fn checked(db: &Connection, s: &Settings, read: &Read, out: String) -> Result<String, Stop> {
    let others = under_other_names(db, s, read)?;
    let n: i64 = others.iter().map(|(_, n)| n).sum();
    if n == 0 {
        return Ok(out);
    }
    let names: Vec<String> = others
        .iter()
        .map(|(name, n)| format!("{name} {n}"))
        .collect();
    let mut stop = Stop::failed(format!(
        "{n} {} of factory {} are stamped with another industry name ({}), not MW_INDUSTRY={}, so this read did not see them. Once a person says they are this factory's, `mw-mem adopt <name>` moves them here",
        read.rows,
        s.factory,
        names.join(", "),
        s.industry
    ));
    stop.out = format!("{out}unread {n} rows under another industry name\n");
    Err(stop)
}

/// The tables whose rows are a factory's, by the `factory` column. Audits
/// are the industry's and are left as they are; a lesson is a factory's only
/// in its own scope.
const TABLES: &[(&str, &str)] = &[
    ("cases", ""),
    ("asks", ""),
    ("holds", ""),
    ("actions", ""),
    ("observations", ""),
    ("triage", ""),
    ("lessons", "AND scope = 'factory'"),
];

/// `adopt <name>`: this factory's rows stamped `<name>` take the settings'
/// industry, one line per table that had any.
pub fn adopt(db: &Connection, s: &Settings, from: &str) -> Result<String, Stop> {
    if from == s.industry {
        return Err(Stop::bad(format!(
            "adopt: {from} is MW_INDUSTRY already; name the other industry the rows carry"
        )));
    }
    let tx = db.unchecked_transaction().map_err(Stop::sql)?;
    let mut out = String::new();
    for (table, more) in TABLES {
        let n = tx
            .execute(
                &format!(
                    "UPDATE {table} SET industry = ?1 WHERE industry = ?2 AND factory = ?3 {more}"
                ),
                params![s.industry, from, s.factory],
            )
            .map_err(Stop::sql)?;
        if n > 0 {
            out.push_str(&format!("adopted {n} {table}\n"));
        }
    }
    tx.commit().map_err(Stop::sql)?;
    if out.is_empty() {
        return Err(Stop::failed(format!(
            "adopt: factory {} has no row under {from}",
            s.factory
        )));
    }
    Ok(out)
}
