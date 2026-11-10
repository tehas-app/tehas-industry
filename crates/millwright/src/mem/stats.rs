//! `stats` and `widen`: outcomes counted per signal, per trait or per skills
//! commit, and the factory lessons that held in another factory too.

use rusqlite::{Connection, OpenFlags, params};

use super::{Settings, Stop, columns, rows};

#[derive(Debug, PartialEq, Eq)]
pub enum Stats {
    /// Per signal and requeues per issue, this factory.
    Signals,
    /// Per trait, the industry.
    Traits,
    /// Per skills commit, this factory, and its shifts from the chat's store.
    Skills,
}

/// Reads what follows `stats`.
pub fn parse(args: &[String]) -> Result<Stats, Stop> {
    match args.first().map(String::as_str) {
        None => Ok(Stats::Signals),
        Some("--by-trait") => Ok(Stats::Traits),
        Some("--by-skills") => Ok(Stats::Skills),
        Some(_) => Err(Stop::usage()),
    }
}

pub fn run(db: &Connection, s: &Settings, st: Stats) -> Result<String, Stop> {
    match st {
        Stats::Signals => signals(db, s),
        Stats::Traits => traits(db, s),
        Stats::Skills => skills(db, s),
    }
}

fn signals(db: &Connection, s: &Settings) -> Result<String, Stop> {
    let p = params![s.industry, s.factory];
    let mut out = String::from("== outcomes per signal, this factory\n");
    let found = rows(
        db,
        "SELECT signal, count(*) AS cases,
            sum(outcome = 'shipped') AS shipped, sum(outcome = 'parked-again') AS again,
            sum(outcome = 'pending') AS pending
         FROM cases WHERE industry = ?1 AND factory = ?2 GROUP BY signal ORDER BY cases DESC",
        p,
    )?;
    out.push_str(&columns(
        &["signal", "cases", "shipped", "again", "pending"],
        &found,
    ));
    out.push_str("== requeues per shipped issue, this factory\n");
    let found = rows(
        db,
        "SELECT issue, count(*) AS cases, max(outcome = 'shipped') AS shipped
         FROM cases WHERE industry = ?1 AND factory = ?2 GROUP BY issue HAVING cases > 1
         ORDER BY cases DESC LIMIT 20",
        p,
    )?;
    out.push_str(&columns(&["issue", "cases", "shipped"], &found));
    Ok(out)
}

fn traits(db: &Connection, s: &Settings) -> Result<String, Stop> {
    // Each case counts once for every word of its traits.
    let words = "WITH RECURSIVE split (id, signal, outcome, word, rest) AS (
        SELECT id, signal, outcome, '', traits || ' ' FROM cases WHERE industry = ?1
        UNION ALL
        SELECT id, signal, outcome, substr(rest, 1, instr(rest, ' ') - 1),
          substr(rest, instr(rest, ' ') + 1) FROM split WHERE rest != '')";
    let mut out = String::from("== outcomes per trait, this industry\n");
    let found = rows(
        db,
        &format!(
            "{words} SELECT word AS trait, count(*) AS cases,
                sum(outcome = 'shipped') AS shipped, sum(outcome = 'parked-again') AS again,
                sum(outcome = 'pending') AS pending
             FROM split WHERE word != '' GROUP BY word ORDER BY cases DESC, word"
        ),
        [&s.industry],
    )?;
    out.push_str(&columns(
        &["trait", "cases", "shipped", "again", "pending"],
        &found,
    ));
    out.push_str("== per trait and signal, this industry\n");
    let found = rows(
        db,
        &format!(
            "{words} SELECT word AS trait, signal, count(*) AS cases,
                sum(outcome = 'shipped') AS shipped, sum(outcome = 'parked-again') AS again
             FROM split WHERE word != '' GROUP BY word, signal ORDER BY cases DESC, word LIMIT 40"
        ),
        [&s.industry],
    )?;
    out.push_str(&columns(
        &["trait", "signal", "cases", "shipped", "again"],
        &found,
    ));
    Ok(out)
}

/// A question to look into, not a verdict: commits saw different issues.
fn skills(db: &Connection, s: &Settings) -> Result<String, Stop> {
    let mut out = String::from("== outcomes per skills commit, this factory\n");
    let found = rows(
        db,
        "SELECT substr(skills, 1, 10) AS commit_, count(*) AS cases,
            sum(outcome = 'shipped') AS shipped, sum(outcome = 'parked-again') AS again,
            sum(outcome = 'pending') AS pending, min(at) AS first, max(at) AS last
         FROM cases WHERE industry = ?1 AND factory = ?2 AND skills != ''
         GROUP BY skills ORDER BY first",
        params![s.industry, s.factory],
    )?;
    out.push_str(&columns(
        &[
            "commit_", "cases", "shipped", "again", "pending", "first", "last",
        ],
        &found,
    ));
    // The chat's store, when there is one to read; only read, never made.
    let Some(chat) = s
        .chat_db
        .as_ref()
        .filter(|p| std::fs::File::open(p).is_ok())
    else {
        return Ok(out);
    };
    out.push_str("== shifts per skills commit, this factory\n");
    let store =
        Connection::open_with_flags(chat, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(Stop::sql)?;
    store
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(Stop::sql)?;
    let found = rows(
        &store,
        "SELECT substr(skills, 1, 10) AS commit_, count(*) AS shifts,
            sum(ended IS NULL) AS unended, round(sum(minutes) / 60.0, 1) AS hours
         FROM shifts WHERE factory = ?1 AND skills IS NOT NULL
         GROUP BY skills ORDER BY min(started)",
        [&s.factory],
    )?;
    out.push_str(&columns(&["commit_", "shifts", "unended", "hours"], &found));
    Ok(out)
}

/// Factory lessons seen in another factory, with the traits the two share.
/// A factory's traits are those of its newest case: the memory, not the
/// settings, so a factory whose settings are gone still counts.
pub fn widen(db: &Connection) -> Result<String, Stop> {
    let found = rows(
        db,
        "SELECT l.id, l.topic, l.industry || '/' || l.factory,
            c.industry || '/' || c.factory, group_concat(c.id, ','),
            (SELECT traits FROM cases WHERE industry = l.industry AND factory = l.factory
              ORDER BY id DESC LIMIT 1),
            (SELECT traits FROM cases WHERE industry = c.industry AND factory = c.factory
              ORDER BY id DESC LIMIT 1)
         FROM lessons l JOIN lesson_cases lc ON lc.lesson = l.id JOIN cases c ON c.id = lc.case_id
         WHERE l.scope = 'factory' AND l.status != 'retired'
           AND (c.industry != l.industry OR c.factory != l.factory)
         GROUP BY l.id, c.industry, c.factory ORDER BY l.id",
        [],
    )?;
    let mut out = String::from(
        "== factory lessons seen in another factory (lesson | from | also | cases | shared traits)\n",
    );
    for r in found {
        let [id, topic, from, also, cases, t1, t2] = &r[..] else {
            continue;
        };
        let theirs: Vec<&str> = t2.split_whitespace().collect();
        let shared: String = t1
            .split_whitespace()
            .filter(|w| theirs.contains(w))
            .map(|w| format!(" {w}"))
            .collect();
        let shared = if shared.is_empty() { " none" } else { &shared };
        out.push_str(&format!(
            "#{id} {topic} | {from} | {also} | cases {cases} | shared:{shared}\n"
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_takes_one_flag_or_none() {
        assert_eq!(parse(&[]), Ok(Stats::Signals));
        assert_eq!(parse(&["--by-trait".into()]), Ok(Stats::Traits));
        assert_eq!(parse(&["--by-skills".into()]), Ok(Stats::Skills));
        assert_eq!(parse(&["--by-day".into()]), Err(Stop::usage()));
    }
}
