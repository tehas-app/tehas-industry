//! One factory's part of a memory that several factories wrote, for a memory
//! of its own.
//!
//! It takes two users: `give` runs as the one whose memory it is and writes
//! the part, a small database, to its output; `take` runs as the factory's
//! and reads it from its input. So the new user never reads the memory of
//! before, and what does not go along was never shown to it: of a hold that
//! another factory set, that it holds and nothing else; and of a lesson that
//! names no factory only one that this factory's own cases alone bore out. The
//! memory of before is copied before it is opened, so it stays as it was.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension as _, params};

use super::{Stop, db};

/// What a row says in place of another factory's words.
const ANOTHER: &str = "another factory";
const ASK: &str = "ask the owner";

/// In a memory that took its part: the highest hold it was given. By it a
/// second part adds only holds that came after.
const TAKEN: &str = "CREATE TABLE IF NOT EXISTS taken (holds INTEGER NOT NULL)";
/// In the part alone: the approvals' records, each by its industry.
const APPROVALS: &str = "CREATE TABLE approvals (industry TEXT NOT NULL, record BLOB NOT NULL)";

/// The tables whose every row names the factory that wrote it.
const OWN: [&str; 6] = [
    "cases",
    "actions",
    "observations",
    "asks",
    "triage",
    "audits",
];

fn failed(at: &Path) -> impl Fn(std::io::Error) -> Stop + '_ {
    move |e| Stop::failed(format!("{}: {e}", at.display()))
}

/// `e` with the file it is of, which a person may have to put aside.
fn of_file(at: &Path, e: Stop) -> Stop {
    Stop {
        why: format!("{}: {}", e.why, at.display()),
        ..e
    }
}

/// Whether `db` is the memory of one factory alone.
pub fn of_one(db: &Connection) -> bool {
    let found = db.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'taken'",
        [],
        |_| Ok(()),
    );
    found.is_ok()
}

/// A folder of this process's own in `at`, which goes with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(at: &Path) -> Result<Scratch, Stop> {
        let dir = at.join(format!(".part-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir)
            .and_then(|()| std::fs::set_permissions(&dir, PermissionsExt::from_mode(0o700)))
            .map_err(failed(&dir))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn is_plain(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|m| m.file_type().is_file())
}

/// Writes the part of `factory` of the memory in the folder `from` to `out`,
/// behind a line with its length, 0 where there is no memory: so a part that
/// was cut is never taken for none. `scratch` is a folder of this user's.
pub fn give(from: &Path, scratch: &Path, factory: &str, out: &mut dyn Write) -> Result<(), Stop> {
    let memory = from.join("memory.db");
    if !is_plain(&memory) {
        return said(out, &[]);
    }
    let sql = |e| of_file(&memory, Stop::sql(e));
    let own = Scratch::new(scratch)?;
    // The journal goes along: with it a write that was cut is taken back.
    for name in ["memory.db-journal", "memory.db"] {
        let at = from.join(name);
        if is_plain(&at) {
            std::fs::copy(&at, own.0.join(name)).map_err(failed(&at))?;
        }
    }
    let part = own.0.join("part.db");
    let copy = db::open(&own.0.join("memory.db")).map_err(|e| of_file(&memory, e))?;
    drop(db::open(&part)?);
    copy.execute("ATTACH ?1 AS part", [part.to_string_lossy()])
        .map_err(sql)?;
    fill(&copy, factory).map_err(|e| of_file(&memory, e))?;
    copy.execute_batch(&APPROVALS.replace("approvals (", "part.approvals ("))
        .map_err(sql)?;
    for (industry, record) in approvals(&from.join("approvals"), factory)? {
        copy.execute(
            "INSERT INTO part.approvals VALUES (?1, ?2)",
            params![industry, record],
        )
        .map_err(sql)?;
    }
    copy.execute_batch("DETACH part").map_err(sql)?;
    let bytes = std::fs::read(&part).map_err(failed(&part))?;
    said(out, &bytes)
}

fn said(out: &mut dyn Write, part: &[u8]) -> Result<(), Stop> {
    writeln!(out, "{}", part.len())
        .and_then(|()| out.write_all(part))
        .and_then(|()| out.flush())
        .map_err(|e| Stop::failed(format!("the part: {e}")))
}

/// The part that [`give`] wrote, whole, and otherwise why not.
fn heard(input: &mut dyn Read) -> Result<Vec<u8>, Stop> {
    let mut all = Vec::new();
    input
        .read_to_end(&mut all)
        .map_err(|e| Stop::failed(format!("the part: {e}")))?;
    let (length, part) = all
        .iter()
        .position(|b| *b == b'\n')
        .map(|at| (&all[..at], &all[at + 1..]))
        .ok_or_else(|| Stop::failed("the part did not come"))?;
    if part.len().to_string().as_bytes() != length {
        return Err(Stop::failed("the part did not come whole"));
    }
    Ok(part.to_vec())
}

/// The columns of `table`, by name.
fn columns(db: &Connection, table: &str) -> Result<String, Stop> {
    let named = "SELECT group_concat(name, ', ') FROM pragma_table_info(?1)";
    db.query_row(named, [table], |r| r.get(0))
        .map_err(Stop::sql)
}

/// The rows of `factory` from the memory `db` into `part`, each with its id.
fn fill(db: &Connection, factory: &str) -> Result<(), Stop> {
    for table in OWN {
        let all = columns(db, table)?;
        db.execute(
            &format!(
                "INSERT INTO part.{table} ({all}) SELECT {all} FROM main.{table}
                 WHERE factory = ?1"
            ),
            [factory],
        )
        .map_err(Stop::sql)?;
    }
    let all = columns(db, "lessons")?;
    db.execute(
        &format!(
            "INSERT INTO part.lessons ({all}) SELECT {all} FROM main.lessons AS l
             WHERE factory = ?1 OR factory IS NULL
               AND EXISTS (SELECT 1 FROM main.lesson_cases WHERE lesson = l.id)
               AND NOT EXISTS (SELECT 1 FROM main.lesson_cases AS c
                 LEFT JOIN part.cases AS own ON own.id = c.case_id
                 WHERE c.lesson = l.id AND own.id IS NULL)"
        ),
        [factory],
    )
    .map_err(Stop::sql)?;
    db.execute_batch(
        "INSERT INTO part.lesson_cases SELECT lesson, case_id FROM main.lesson_cases
         WHERE lesson IN (SELECT id FROM part.lessons) AND case_id IN (SELECT id FROM part.cases)",
    )
    .map_err(Stop::sql)?;
    let all = columns(db, "holds")?;
    db.execute(
        &format!(
            "INSERT INTO part.holds ({all}) SELECT {all} FROM main.holds
             WHERE factory = ?1 AND (scope = 'all' OR target = ?1)"
        ),
        [factory],
    )
    .map_err(Stop::sql)?;
    db.execute(
        "INSERT INTO part.holds
           (id, at, industry, factory, scope, target, issues, who, lifts_when, text)
         SELECT id, at, industry, ?2, scope, target, issues, ?2, ?3, ?3 FROM main.holds
         WHERE factory != ?1 AND lifted_at IS NULL AND (scope = 'all' OR target = ?1)",
        params![factory, ANOTHER, ASK],
    )
    .map_err(Stop::sql)?;
    Ok(())
}

/// The approvals' records of `factory` below `at`, a folder for each industry.
fn approvals(at: &Path, factory: &str) -> Result<Vec<(String, Vec<u8>)>, Stop> {
    let mut out = Vec::new();
    let Ok(industries) = std::fs::read_dir(at) else {
        return Ok(out);
    };
    for industry in industries.flatten() {
        let record = industry.path().join(factory);
        let named = industry.file_name().into_string();
        if let (Ok(name), true, true) = (
            named,
            industry.file_type().is_ok_and(|t| t.is_dir()),
            is_plain(&record),
        ) {
            out.push((name, std::fs::read(&record).map_err(failed(&record))?));
        }
    }
    Ok(out)
}

/// Adds the part on `input` to the memory of `factory` in the folder `to`,
/// whole or not at all. The first adds every row with its id; a later one
/// only the holds that came since and still hold, under ids of this memory. A
/// first where there was no memory counts too: this one began by itself.
pub fn take(to: &Path, factory: &str, input: &mut dyn Read) -> Result<(), Stop> {
    let bytes = heard(input)?;
    let own = Scratch::new(to)?;
    let part = own.0.join("part.db");
    std::fs::write(&part, &bytes).map_err(failed(&part))?;
    let at = to.join("memory.db");
    let sql = |e| of_file(&at, Stop::sql(e));
    let mut memory = db::open(&at).map_err(|e| of_file(&at, e))?;
    if !bytes.is_empty() {
        memory
            .execute("ATTACH ?1 AS part", [part.to_string_lossy()])
            .map_err(sql)?;
    }
    let tx = memory.transaction().map_err(sql)?;
    tx.execute_batch(TAKEN).map_err(sql)?;
    let before: Option<i64> = tx
        .query_row("SELECT holds FROM taken", [], |r| r.get(0))
        .optional()
        .map_err(sql)?;
    if bytes.is_empty() {
        if before.is_none() {
            tx.execute_batch("INSERT INTO taken VALUES (0)")
                .map_err(sql)?;
        }
        return tx.commit().map_err(sql);
    }
    if let Some(before) = before {
        let all = columns(&tx, "holds")
            .map_err(|e| of_file(&at, e))?
            .replacen("id, ", "", 1);
        tx.execute(
            &format!(
                "INSERT INTO main.holds ({all}) SELECT {all} FROM part.holds
                 WHERE id > ?1 AND lifted_at IS NULL ORDER BY id"
            ),
            [before],
        )
        .map_err(sql)?;
        tx.execute(
            "UPDATE taken SET holds = max(holds, (SELECT coalesce(max(id), 0) FROM part.holds))",
            [],
        )
        .map_err(sql)?;
    } else {
        for table in OWN.iter().chain(&["lessons", "lesson_cases", "holds"]) {
            let all = columns(&tx, table).map_err(|e| of_file(&at, e))?;
            tx.execute_batch(&format!(
                "INSERT INTO main.{table} ({all}) SELECT {all} FROM part.{table}"
            ))
            .map_err(sql)?;
        }
        tx.execute_batch("INSERT INTO taken SELECT coalesce(max(id), 0) FROM part.holds")
            .map_err(sql)?;
        records(&tx, to, factory)?;
    }
    tx.commit().map_err(sql)
}

/// The approvals' records of the part, written below `to` where none stands.
fn records(db: &Connection, to: &Path, factory: &str) -> Result<(), Stop> {
    let mut asked = db
        .prepare("SELECT industry, record FROM part.approvals")
        .map_err(Stop::sql)?;
    let rows = asked
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })
        .map_err(Stop::sql)?;
    for row in rows {
        let (industry, record) = row.map_err(Stop::sql)?;
        if !super::is_industry_name(&industry) {
            return Err(Stop::failed(format!(
                "the approvals' record of {industry:?}: not the name of an industry"
            )));
        }
        let folder = to.join("approvals").join(industry);
        let at = folder.join(factory);
        if at.symlink_metadata().is_ok() {
            continue;
        }
        std::fs::create_dir_all(&folder).map_err(failed(&folder))?;
        settings::write_atomic(&at, &record, 0o640).map_err(failed(&at))?;
    }
    Ok(())
}

/// The holds that stand in the memory in the folder `at`, a line each, in
/// words for a person. Nothing where there is no memory.
pub fn standing(at: &Path) -> Result<String, Stop> {
    let file = at.join("memory.db");
    if !is_plain(&file) {
        return Ok(String::new());
    }
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
    let db = Connection::open_with_flags(&file, flags).map_err(Stop::sql)?;
    let mut ask = db
        .prepare(
            "SELECT 'hold ' || id || ' on ' || CASE scope
                WHEN 'issues' THEN 'issues ' || trim(issues, ',')
                WHEN 'factory' THEN target ELSE 'all' END ||
                ', set by ' || who || ', until ' || lifts_when || ': ' || text
             FROM holds WHERE lifted_at IS NULL ORDER BY id",
        )
        .map_err(Stop::sql)?;
    let rows = ask.query_map([], |row| row.get::<_, String>(0));
    let lines: Result<Vec<String>, _> = rows.map_err(Stop::sql)?.collect();
    let lines = lines.map_err(Stop::sql)?;
    Ok(lines.iter().map(|l| format!("{l}\n")).collect())
}
