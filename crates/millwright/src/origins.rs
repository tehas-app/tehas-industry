//! Where each issue of the tickets index came from: the site's own id of it,
//! its page, its type, the issue it is a part of and when it was filed. The
//! work orders take issues in by it.
//!
//! A table of its own beside the index's, made only for a caller that asks
//! for it ([`Index::keep_origins`]). An index made before it holds issues
//! whose origins were never read, so the site's history is read once more, a
//! page at a time ([`read_history`]). Three rows in `cursors` keep track:
//!
//! - [`ORIGINS_OF`]: the repository that the origins were read from.
//! - [`ORIGINS_AT`]: what the tickets' cursor was when the last page was
//!   written with its origins. When the two are equal, no issue lacks its
//!   origin: the project is joined. A program that knows no origins moves
//!   the tickets' cursor alone, and the gap shows.
//! - [`ORIGINS`]: how far the reading of the history has come.

use std::num::NonZeroU32;
use std::sync::Arc;

use rusqlite::{Connection, params};
use tehas_ports::{At, Bound, Cursor, Kind, PortName, Site, TicketDelta, TicketKey};

use crate::site::{self, BATCH, Said};
use crate::tickets::{
    Index, TICKETS, Ticket, sqlerr, stored, unsigned, write_cursor, write_tickets,
};

const ORIGINS: &str = "origins";
const ORIGINS_AT: &str = "origins-at";
const ORIGINS_OF: &str = "origins-of";

const TABLE: &str = "
CREATE TABLE IF NOT EXISTS origins (
  project TEXT NOT NULL,
  number INTEGER NOT NULL,
  stable_id TEXT,
  url TEXT,
  kind TEXT,
  has_parent INTEGER NOT NULL,
  parent_stable_id TEXT,
  created INTEGER NOT NULL,
  read_at INTEGER NOT NULL,
  PRIMARY KEY (project, number)
);
CREATE INDEX IF NOT EXISTS origins_stable ON origins (stable_id);
CREATE INDEX IF NOT EXISTS origins_created ON origins (created);
";

/// An issue as the site last gave it, with its state and labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub project: String,
    pub number: u64,
    /// The site's own id of it. None when no read gave one.
    pub stable_id: Option<String>,
    pub url: Option<String>,
    /// Its type, by the site's name.
    pub kind: Option<String>,
    pub parent: PartOf,
    pub open: bool,
    pub labels: Vec<String>,
    pub created: At,
    pub read_at: At,
}

/// The issue that another one is a part of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartOf {
    Nothing,
    /// The one with this id of the site.
    Issue(String),
    /// One whose id the read did not give.
    Unknown,
}

impl Index {
    /// From here on this index keeps origins too, as read at `read_at`.
    pub fn keep_origins(&mut self, read_at: At) -> Result<(), String> {
        self.db.execute_batch(TABLE).map_err(sqlerr)?;
        self.origins = Some(read_at);
        Ok(())
    }

    /// Forgets the project's origins when they were read from another
    /// repository than `repo`: the same numbers are other issues there. A
    /// repository's name is compared without case.
    pub fn origins_of(&mut self, project: &str, repo: &str) -> Result<(), String> {
        let repo = repo.trim().to_lowercase();
        if self.origins.is_none() || self.cursor(project, ORIGINS_OF)?.as_ref() == Some(&repo) {
            return Ok(());
        }
        let tx = self.db.transaction().map_err(sqlerr)?;
        tx.execute("DELETE FROM origins WHERE project = ?1", params![project])
            .map_err(sqlerr)?;
        delete_cursor(&tx, project, ORIGINS)?;
        delete_cursor(&tx, project, ORIGINS_AT)?;
        write_cursor(&tx, project, ORIGINS_OF, &repo)?;
        tx.commit().map_err(sqlerr)
    }

    /// Whether every issue that the index has read has its origin.
    pub fn origins_joined(&self, project: &str) -> Result<bool, String> {
        let at = self.cursor(project, ORIGINS_AT)?;
        Ok(at.is_some() && at == self.cursor(project, TICKETS)?)
    }

    /// Whether the project's history was read to its end once.
    pub fn history_was_read(&self, project: &str) -> Result<bool, String> {
        Ok(self.cursor(project, ORIGINS_AT)?.is_some())
    }

    /// Writes one page of the changes of `site`'s tickets and the cursor
    /// after it, as one. Its origins go with it when the index keeps them,
    /// and a project that was joined stays joined.
    pub fn put_page(
        &mut self,
        site: &dyn Site,
        project: &str,
        page: &TicketDelta,
    ) -> Result<(), String> {
        let joined = self.origins.is_some() && self.origins_joined(project)?;
        let read_at = self.origins;
        let tx = self.db.transaction().map_err(sqlerr)?;
        put(&tx, site, project, page, read_at)?;
        write_cursor(&tx, project, TICKETS, page.next.as_str())?;
        if joined {
            write_cursor(&tx, project, ORIGINS_AT, page.next.as_str())?;
        }
        tx.commit().map_err(sqlerr)
    }

    /// The project's origins, the oldest filing first.
    pub fn origins(&self, project: &str) -> Result<Vec<Origin>, String> {
        self.origins_where("o.project = ?1", params![project])
    }

    /// The issues of other projects than `not` that were filed at `created`.
    /// A site keeps that time when it moves an issue.
    pub fn filed_with(&self, created: At, not: &str) -> Result<Vec<Origin>, String> {
        self.origins_where(
            "o.created = ?1 AND o.project != ?2",
            params![created.secs(), not],
        )
    }

    fn origins_where(
        &self,
        only: &str,
        of: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<Origin>, String> {
        if self.origins.is_none() {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .db
            .prepare(&format!(
                "SELECT o.project, o.number, o.stable_id, o.url, o.kind, o.has_parent,
                   o.parent_stable_id, o.created, o.read_at, t.state, t.labels
                 FROM origins o JOIN tickets t ON t.project = o.project AND t.number = o.number
                 WHERE {only} ORDER BY o.created, o.project, o.number"
            ))
            .map_err(sqlerr)?;
        let rows = stmt
            .query_map(of, |r| {
                let parent = match (r.get(5)?, r.get(6)?) {
                    (false, _) => PartOf::Nothing,
                    (true, Some(id)) => PartOf::Issue(id),
                    (true, None) => PartOf::Unknown,
                };
                let origin = Origin {
                    project: r.get(0)?,
                    number: 0,
                    stable_id: r.get(2)?,
                    url: r.get(3)?,
                    kind: r.get(4)?,
                    parent,
                    open: r.get::<_, String>(9)? == "open",
                    labels: Vec::new(),
                    created: At::new(r.get(7)?),
                    read_at: At::new(r.get(8)?),
                };
                Ok((origin, r.get::<_, i64>(1)?, r.get::<_, String>(10)?))
            })
            .map_err(sqlerr)?;
        rows.map(|row| {
            let (origin, number, labels) = row.map_err(sqlerr)?;
            let name = format!("origin {}#{number}", origin.project);
            Ok(Origin {
                number: unsigned(number, "number", &name)?,
                labels: serde_json::from_str(&labels)
                    .map_err(|e| format!("tickets index: labels of {name}: {e}"))?,
                ..origin
            })
        })
        .collect()
    }
}

/// Reads one more page, of at most `max` changes, of a history whose
/// origins are not all here, and says whether there is more. A project that
/// is joined, or an index that keeps no origins, asks the site nothing.
///
/// It comes after the pass's own read of the tickets' changes. It writes the
/// issues too, and with its last page the tickets' cursor moves to the end
/// of the history: else an issue that changed between the two reads would
/// be passed over. The page before it leaves that cursor alone.
///
/// A page with issues and no id among them fails and moves nothing. An
/// adapter that gives no ids would otherwise end joined, and an issue that
/// never changes again would never get one.
pub async fn read_history(
    site: &Arc<dyn Site>,
    said: &Said,
    index: &mut Index,
    project: &str,
    max: NonZeroU32,
) -> Result<bool, String> {
    if index.origins.is_none() || index.origins_joined(project)? {
        return Ok(false);
    }
    let from = match index.cursor(project, ORIGINS)? {
        Some(at) => Some(at),
        None => index.cursor(project, ORIGINS_AT)?,
    };
    let from = from.map(Cursor::new);
    let delta = site::pass(site, said, move |h| {
        let mut t = match h.tickets(&BATCH) {
            Ok(t) => t,
            Err(o) => return (Err(o), Vec::new()),
        };
        let got = t.delta(from.as_ref(), Bound::from(max));
        (got, site::taken(PortName::Tickets, &mut *t))
    })
    .await
    .map_err(|o| site::failed("the tickets' history", &o))?;
    if !delta.tickets.is_empty() && delta.tickets.iter().all(|t| t.digest.stable_id.is_none()) {
        return Err(format!(
            "the tickets' history: the site gave no id of its own for any of {} issues",
            delta.tickets.len()
        ));
    }
    let read_at = index.origins;
    let tx = index.db.transaction().map_err(sqlerr)?;
    put(&tx, &**site, project, &delta, read_at)?;
    let next = delta.next.as_str();
    if delta.more {
        write_cursor(&tx, project, ORIGINS, next)?;
    } else {
        delete_cursor(&tx, project, ORIGINS)?;
        write_cursor(&tx, project, ORIGINS_AT, next)?;
        write_cursor(&tx, project, TICKETS, next)?;
    }
    tx.commit().map_err(sqlerr)?;
    Ok(delta.more)
}

fn delete_cursor(db: &Connection, project: &str, what: &str) -> Result<(), String> {
    db.execute(
        "DELETE FROM cursors WHERE project = ?1 AND what = ?2",
        params![project, what],
    )
    .map(|_| ())
    .map_err(sqlerr)
}

fn put(
    db: &Connection,
    site: &dyn Site,
    project: &str,
    page: &TicketDelta,
    read_at: Option<At>,
) -> Result<(), String> {
    let rows: Vec<Ticket> = page
        .tickets
        .iter()
        .filter_map(|t| {
            let labels = t.digest.marks.iter().map(|m| site.mark_name(m));
            Ticket::of_ticket(t, labels.filter(|w| !w.is_empty()).collect())
        })
        .collect();
    write_tickets(db, project, &rows)?;
    let Some(read_at) = read_at else {
        return Ok(());
    };
    for t in &page.tickets {
        let d = &t.digest;
        // As `Ticket::of_ticket`: what is no issue number has no row.
        let TicketKey::Number(n) = &d.key else {
            continue;
        };
        let row = format!("origin {project}#{n}");
        // A read that gives no id or no page proves nothing, so it takes
        // none away. A parent without an id is not the parent of before.
        db.execute(
            "INSERT INTO origins (project, number, stable_id, url, kind, has_parent,
               parent_stable_id, created, read_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (project, number) DO UPDATE SET
               stable_id = coalesce(excluded.stable_id, stable_id),
               url = coalesce(excluded.url, url), kind = excluded.kind,
               has_parent = excluded.has_parent, parent_stable_id = excluded.parent_stable_id,
               created = excluded.created, read_at = excluded.read_at",
            params![
                project,
                stored(n.get(), "number", &row)?,
                d.stable_id.as_ref().map(|i| i.as_str()),
                d.url.as_ref().map(|u| u.as_str()),
                d.kind.as_ref().and_then(kind_name),
                d.parent.is_some(),
                d.parent_stable_id.as_ref().map(|i| i.as_str()),
                d.created.secs(),
                read_at.secs(),
            ],
        )
        .map_err(sqlerr)?;
    }
    Ok(())
}

/// The site's name of a type. None for one that this copy does not know.
fn kind_name(kind: &Kind) -> Option<&str> {
    Some(match kind {
        Kind::Feature => "Feature",
        Kind::Bug => "Bug",
        Kind::Task => "Task",
        Kind::Epic => "Epic",
        Kind::Other(name) => name.as_str(),
        _ => return None,
    })
}
