//! The typed reads of millwright's own tickets index that the
//! `millwright-decisions` and `millwright-inbox` verbs of `industry-mcp`
//! answer from. The index is this crate's ([`crate::tickets`]), so its
//! tables are read here and nowhere else.

use crate::records;

/// The one SQL statement of the decisions: the comments of `projects` that
/// carry a decision, newest first. `Index::past` is not used: it keeps only a
/// decision that started a cycle, and the records answer for `person` and `ask`
/// too. The author is narrowed by its fold (`queue::login::login_fold`) and then
/// decided in Rust with [`queue::login::same_login`], not matched by SQL's `=`
/// alone: the index holds the login GitHub returned and the settings hold what
/// a person typed, and a record that silently vanished over a letter's case or
/// a `[bot]` is the failure these verbs exist to prevent. `?1` is the issue
/// when one is named; then the projects; then the fold of each login asked
/// for; then the limit.
fn decision_sql(projects: usize, folded: usize) -> String {
    let marks = |from: usize, count: usize| {
        (0..count)
            .map(|i| format!("?{}", from + i))
            .collect::<Vec<_>>()
            .join(", ")
    };
    // The projects, then the fold of each login asked for, then the limit:
    // each block is numbered from the one before it.
    let projects_at = 2;
    let fold_at = projects_at + projects;
    let limit_at = fold_at + folded;
    format!(
        "SELECT c.project, c.number, c.id, c.created_at, c.body,
           lower(replace(c.author, '[bot]', '')),
           t.pull, t.state, t.state_reason, t.merged, t.labels, c.decision, c.author_kind
         FROM comments c JOIN tickets t ON t.project = c.project AND t.number = c.number
         WHERE c.project IN ({projects})
           AND (c.author_kind = 'ours'
             OR (c.author_kind = 'legacy' AND lower(replace(c.author, '[bot]', '')) IN ({folds})))
           AND c.decision IS NOT NULL
           AND (?1 IS NULL OR c.number = ?1)
         ORDER BY c.created_at DESC, c.id DESC LIMIT ?{limit}",
        projects = marks(projects_at, projects),
        folds = marks(fold_at, folded),
        limit = limit_at,
    )
}

/// The one SQL statement of the inbox: the tickets of `projects`, newest
/// first, with the last comment written on each. Which of them carry `label`
/// the reader decides, from the ticket's own labels: a comment's words park
/// nothing. Issues only: millwright parks issues, so a pull request is not
/// the caller's inbox, as the reader of the index's own `github` filters
/// them out.
fn inbox_sql(projects: usize) -> String {
    let marks = (0..projects)
        .map(|i| format!("?{}", i + 2))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "SELECT t.project, t.number, t.title, t.state, t.pull, t.state_reason,
           t.merged, t.labels, t.updated_at,
           (SELECT c.id FROM comments c WHERE c.project = t.project AND c.number = t.number
             ORDER BY c.created_at DESC, c.id DESC LIMIT 1),
           (SELECT c.author FROM comments c WHERE c.project = t.project AND c.number = t.number
             ORDER BY c.created_at DESC, c.id DESC LIMIT 1),
           (SELECT c.created_at FROM comments c WHERE c.project = t.project AND c.number = t.number
             ORDER BY c.created_at DESC, c.id DESC LIMIT 1),
           (SELECT c.body FROM comments c WHERE c.project = t.project AND c.number = t.number
             ORDER BY c.created_at DESC, c.id DESC LIMIT 1)
         FROM tickets t
         WHERE t.project IN ({marks}) AND t.pull = 0
         ORDER BY t.updated_at DESC, t.number DESC LIMIT ?1"
    )
}

/// The most projects one statement is given, well under SQLite's own bound.
const PROJECTS_MAX: usize = 64;

/// The tickets index of the settings, read for the two millwright verbs.
pub struct Store {
    db: rusqlite::Connection,
}

/// The arguments of one statement, in the order its `?n` are numbered.
struct Arguments<'a> {
    /// Each argument as a reference to the value the caller holds. A `&str`
    /// is held as the `&str` itself, which is what rusqlite binds: a `&&str`
    /// is not `ToSql`, and a `&&&str`, what `with` of a `&str` gives, neither.
    args: Vec<Arg<'a>>,
}

/// One argument of a statement.
enum Arg<'a> {
    Value(&'a dyn rusqlite::ToSql),
    Text(&'a str),
}

impl<'a> Arguments<'a> {
    fn new() -> Arguments<'a> {
        Arguments { args: Vec::new() }
    }

    fn with<T: rusqlite::ToSql>(mut self, value: &'a T) -> Arguments<'a> {
        self.args.push(Arg::Value(value));
        self
    }

    /// A text argument. rusqlite binds `&str` directly; `with` on a `&str`
    /// would push a `&&&str`, which binds to nothing and fails at run time.
    fn text(mut self, value: &'a str) -> Arguments<'a> {
        self.args.push(Arg::Text(value));
        self
    }

    /// The projects at the end of the list, the `IN (...)` of the statement.
    fn many(mut self, projects: &'a [String]) -> Arguments<'a> {
        self.args.extend(projects.iter().map(|p| Arg::Value(p)));
        self
    }

    /// The arguments in the order the statement numbers them, which is what
    /// rusqlite's `query` and `query_row` take.
    fn as_params(&self) -> Vec<&dyn rusqlite::ToSql> {
        self.args
            .iter()
            .map(|a| match a {
                Arg::Value(v) => *v,
                Arg::Text(t) => t as &dyn rusqlite::ToSql,
            })
            .collect()
    }
}

/// One statement, its arguments, and its rows, read whole.
trait PrepareAndMap {
    fn prepare_and_map<T>(
        &self,
        sql: &str,
        args: Arguments<'_>,
        map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, String>;
}

impl PrepareAndMap for rusqlite::Connection {
    fn prepare_and_map<T>(
        &self,
        sql: &str,
        args: Arguments<'_>,
        map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, String> {
        let mut stmt = self.prepare(sql).map_err(|e| format!("{sql}: {e}"))?;
        // rusqlite takes each argument as a reference to what implements
        // `ToSql`, which for a text argument is the `&str` it holds.
        let bound = args.as_params();
        let rows = stmt
            .query_map(bound.as_slice(), map)
            .map_err(|e| format!("{sql}: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }
}

impl Store {
    /// Open the index read of itself. The schema is millwright's: a database
    /// that is not one is refused, not answered empty (rule 2).
    pub fn open(path: &std::path::Path) -> Result<Store, String> {
        // Read only, never created: a wrong path says so plainly, and an
        // open that could write would leave an empty database to be found
        // by every later run.
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        let tables: i64 = db
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table'
                   AND name IN ('tickets', 'comments')",
                [],
                |r| r.get(0),
            )
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if tables != 2 {
            return Err(format!(
                "{}: not millwright's tickets index (no tickets and comments)",
                path.display()
            ));
        }
        // Schema 1 kept comments by GitHub's number and their markers in
        // the text; millwright empties such an index when its next run
        // opens it and reads it again (I4 slice 14).
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if version < crate::tickets::VERSION {
            return Err(format!(
                "{}: millwright's tickets index of an older schema; its next run reads it again",
                path.display()
            ));
        }
        Ok(Store { db })
    }

    /// Whether millwright's last sync of `project` left more of its history
    /// to read (the index's `more` cursor).
    pub fn catching_up(&self, project: &str) -> Result<bool, String> {
        let rows = self.db.prepare_and_map(
            "SELECT since FROM cursors WHERE project = ?1 AND what = 'more'",
            Arguments::new().text(project),
            |r| r.get::<_, String>(0),
        )?;
        Ok(rows.iter().any(|s| s == "1"))
    }

    /// Whether the index holds the ticket `issue` of `project`.
    fn holds(&self, project: &str, issue: u64) -> Result<bool, String> {
        let issue = stored(issue, "number", format_args!("ticket {project}#{issue}"))?;
        let n: i64 = self
            .db
            .query_row(
                "SELECT count(*) FROM tickets WHERE project = ?1 AND number = ?2",
                rusqlite::params![project, issue],
                |r| r.get(0),
            )
            .map_err(|e| format!("tickets: {e}"))?;
        Ok(n > 0)
    }

    /// The bot's parks on `issue` written after `after`, oldest first. The
    /// author is matched on its fold, which is what the statement's `=` can
    /// reach, and then with `same_login`, which is what an account means: the
    /// same rows answer both whether the decision was parked and what its sig
    /// is, so one comment cannot say parked and another give the sig.
    fn parks_of_bot(
        &self,
        project: &str,
        issue: u64,
        after: &str,
        bot: &str,
        me: &str,
    ) -> Result<Vec<String>, String> {
        let fold = queue::login::login_fold(bot);
        // The factory's bot is millwright's App, `ours`, or an App of its
        // own: a Bot account of the id millwright's last run read for it by
        // its login (the index's `bot-id`), never its login. With no id
        // known, no comment is that bot's. A comment a 1.x index brought
        // over is told by its login, for one release.
        let bot_is_me = i64::from(queue::login::same_login(bot, me));
        let bot_id = self.bot_id(project)?;
        let issue = stored(issue, "number", format_args!("ticket {project}#{issue}"))?;
        let rows = self.db.prepare_and_map(
            "SELECT p.park_sig FROM comments p
               JOIN tickets pt ON pt.project = p.project AND pt.number = p.number
             WHERE p.project = ?1 AND p.number = ?2 AND p.created_at > ?3
               AND ((?5 = 1 AND p.author_kind = 'ours')
                 OR (?5 = 0 AND p.author_kind = 'bot' AND p.author_id = ?6)
                 OR (p.author_kind = 'legacy' AND lower(replace(p.author, '[bot]', '')) = ?4))
               AND pt.pull = 0 AND p.park_sig IS NOT NULL
             ORDER BY p.created_at ASC, p.id ASC",
            Arguments::new()
                .text(project)
                .with(&issue)
                .text(after)
                .text(&fold)
                .with(&bot_is_me)
                .with(&bot_id),
            |r| r.get::<_, Option<String>>(0),
        )?;
        Ok(rows
            .into_iter()
            // A row whose column holds no sig is not a park the record can
            // answer for, whatever it was written as.
            .filter_map(|sig| sig.filter(|s| records::is_sig(s)))
            .collect())
    }

    /// The id of the factory's own App's bot account, as millwright's last
    /// run read it; None where none was read.
    fn bot_id(&self, project: &str) -> Result<Option<String>, String> {
        let rows = self.db.prepare_and_map(
            "SELECT since FROM cursors WHERE project = ?1 AND what = 'bot-id'",
            Arguments::new().text(project),
            |r| r.get::<_, String>(0),
        )?;
        Ok(rows.into_iter().next())
    }

    /// The comments of `project`s `issue`, oldest first, at most
    /// [`records::COMMENTS_MAX`], each with its marker line taken off.
    fn comments(&self, project: &str, issue: u64) -> Result<Vec<records::Said>, String> {
        let limit = records::COMMENTS_MAX as i64;
        let name = format!("ticket {project}#{issue}");
        let issue = stored(issue, "number", &name)?;
        let rows = self.db.prepare_and_map(
            "SELECT id, author, created_at, body FROM comments
                 WHERE project = ?1 AND number = ?2
                 ORDER BY created_at DESC, id DESC LIMIT ?3",
            Arguments::new().with(&project).with(&issue).with(&limit),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )?;
        let mut out: Vec<records::Said> = rows
            .into_iter()
            .map(|(id, by, at, body)| records::Said {
                id,
                by,
                at,
                text: records::said_text(&body),
            })
            .collect();
        out.reverse();
        Ok(out)
    }
}

impl records::Records for Store {
    /// Millwright's decisions, newest first, each with the precedent its
    /// comment named and how it ended. The park that ends a decision is one of
    /// `bot`'s comments, of the same kind of ticket, as the index's own
    /// `Index::past` reads it, and it is the same comment that gives the
    /// record its sig.
    fn decisions(
        &self,
        projects: &[String],
        me: &str,
        bot: &str,
        limit: u64,
    ) -> Result<Vec<records::Decision>, String> {
        let projects = bounded(projects)?;
        // Read the rows whole before anything else is prepared: rusqlite lets
        // one statement read at a time on a connection, and a decision's
        // comments are read after.
        let issue: Option<i64> = None;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        // The fold narrows the rows in SQL and Rust decides from them: the
        // index holds what GitHub returned and the settings hold what a person
        // typed, and GitHub's logins care for neither the case of a letter nor
        // the App's `[bot]`. Two folds: millwright's own comments, and the bot's
        // parks, read again per decision.
        let rows = self.db.prepare_and_map(
            &decision_sql(projects.len(), 2),
            Arguments::new()
                .with(&issue)
                .many(&projects)
                .text(&queue::login::login_fold(me))
                .text(&queue::login::login_fold(bot))
                .with(&limit),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, bool>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, bool>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                    r.get::<_, String>(12)?,
                ))
            },
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for (
            project,
            issue,
            comment,
            at,
            body,
            folded,
            pull,
            state,
            reason,
            merged,
            labels,
            action,
            kind,
        ) in rows
        {
            // Millwright's own are the App's account, `ours`; a comment a
            // 1.x index brought over is told by its login, for one release.
            if kind != "ours" && !queue::login::same_login(&folded, me) {
                continue;
            }
            let row = format!("decision {comment} of {project}#{issue}");
            let issue = unsigned(issue, "number", &row)?;
            // The action is the word of millwright's marker on the comment,
            // which the index read from the markers the adapter gave
            // (I4 slice 14), as millwright wrote it: what it did. A word
            // that is none of millwright's actions is no record.
            if !records::is_kind(&action) {
                continue;
            }
            let precedents = records::cited(&body, &project, issue, |p, n| {
                self.holds(p, n).unwrap_or(false)
            });
            let comments = self.comments(&project, issue)?;
            // The park that ended the decision, and the sig it carries, come
            // from one read of the same rows: the bot's own parks of this
            // ticket written after the decision.
            let parks = self.parks_of_bot(&project, issue, &at, bot, me)?;
            let then = records::then(!parks.is_empty(), || {
                queue::ticket::resolution(pull, &state, reason.as_deref(), merged, &labels)
            });
            // The decision's own comment carries no sig: the park does.
            let sig = parks.into_iter().next();
            out.push(records::Decision {
                sig,
                project,
                issue,
                comment,
                action,
                at,
                then,
                precedents,
                comments,
            });
        }
        Ok(out)
    }

    /// The tickets of `projects` that carry the stop label, newest first.
    fn left(
        &self,
        projects: &[String],
        label: &str,
        limit: u64,
    ) -> Result<Vec<records::Left>, String> {
        let projects = bounded(projects)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = self.db.prepare_and_map(
            &inbox_sql(projects.len()),
            Arguments::new().with(&limit).many(&projects),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, bool>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                ))
            },
        )?;
        rows.into_iter()
            // The labels are kept as JSON, so a read that does not parse is
            // no ticket at all rather than one with no labels (rule 2).
            .filter(|(_, _, _, _, _, _, _, labels, _, _, _, _, _)| {
                serde_json::from_str::<Vec<String>>(labels).is_ok()
            })
            .filter(|(_, _, _, _, _, _, _, labels, _, _, _, _, _)| {
                records::has_label(labels, label)
            })
            .map(
                |(
                    project,
                    issue,
                    title,
                    state,
                    pull,
                    reason,
                    merged,
                    labels,
                    at,
                    id,
                    by,
                    said_at,
                    body,
                )| {
                    let row = format!("ticket {project}#{issue}");
                    let issue = unsigned(issue, "number", &row)?;
                    let said = match (id, by, said_at, body) {
                        (Some(id), Some(by), Some(at), Some(body)) => Some(records::Said {
                            id,
                            by,
                            at,
                            text: records::said_text(&body),
                        }),
                        _ => None,
                    };
                    Ok(records::Left {
                        resolution: queue::ticket::resolution(
                            pull,
                            &state,
                            reason.as_deref(),
                            merged,
                            &labels,
                        ),
                        project,
                        issue,
                        title,
                        state,
                        at,
                        said,
                    })
                },
            )
            .collect()
    }
}

// SQLite keeps integers as i64 and the records' numbers are u64. Every number
// crosses between the two through these, so one out of range refuses its row
// by field and row instead of a bare number from rusqlite (rule 2).

/// `n`, the `field` of `row`, as SQLite keeps it.
fn stored(n: u64, field: &str, row: impl std::fmt::Display) -> Result<i64, String> {
    i64::try_from(n).map_err(|_| format!("tickets: {field} {n} of {row} is too large to keep"))
}

/// `n`, the `field` of `row` as SQLite kept it, as the records' number.
fn unsigned(n: i64, field: &str, row: impl std::fmt::Display) -> Result<u64, String> {
    u64::try_from(n).map_err(|_| format!("tickets: {field} {n} of {row} is below zero"))
}

/// The projects a statement is given, refused when there are none or more
/// than one statement can name.
fn bounded(projects: &[String]) -> Result<Vec<String>, String> {
    if projects.is_empty() {
        return Err("no factory is allowed to millwright".into());
    }
    if projects.len() > PROJECTS_MAX {
        return Err(format!(
            "{} factories is more than {PROJECTS_MAX}",
            projects.len()
        ));
    }
    Ok(projects.to_vec())
}
