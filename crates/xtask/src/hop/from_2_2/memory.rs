//! The holds of the hops from 2.2 and 2.3: in the one memory that 2.2's sessions
//! share, and in the memory of its own that each factory has since 2.3.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Output, Stdio};
use std::time::{Duration, Instant};

use super::super::host::{Host, MILLWRIGHT, Programs, WITHIN, hex};
use super::{FACTORIES, Factory};

/// The industry whose memory it is, as a session has it in its environment.
const INDUSTRY: &str = "acme";
/// What this tree says in place of the words of another factory's hold.
const ANOTHER: &str = "another factory";
const ASK: &str = "ask the owner";

/// A hold as `mem hold list` prints it, a tab between two of its fields: its
/// number, when it was set, its scope, the factory it is on, the issues, who
/// set it, what lifts it and its text.
pub(in crate::hop) type Hold = Vec<String>;

/// The folders of the memories: the shared one, and each factory's own.
pub(in crate::hop) struct Memory<'a> {
    host: &'a Host,
    shared: PathBuf,
    scratch: PathBuf,
}

impl Memory<'_> {
    pub(super) fn new(host: &Host) -> Result<Memory<'_>, String> {
        let memory = Memory {
            host,
            shared: host.dir.join("agent/memory"),
            scratch: host.dir.join("agent/tmp"),
        };
        for f in &FACTORIES {
            let record = memory.shared.join("approvals").join(INDUSTRY);
            made(&record)?;
            made(&memory.own(f))?;
            // By hand: no approval is given in this run. It is longer than a
            // pipe holds, so a part that is half read is still being given.
            let record = record.join(f.name);
            let text = format!("{}, an approval\n", f.word).repeat(16 << 10);
            std::fs::write(&record, text).map_err(|e| format!("{}: {e}", record.display()))?;
        }
        made(&memory.scratch)?;
        Ok(memory)
    }

    /// The folder of the memory that `f` has on this tree.
    fn own(&self, f: &Factory) -> PathBuf {
        self.host.dir.join("mills").join(f.name).join("memory")
    }

    /// `mem hold` with `args`, by a session of `f` whose memory is in `folder`.
    fn hold(
        &self,
        p: &Programs,
        folder: &Path,
        f: &Factory,
        args: &[&str],
    ) -> Result<String, String> {
        self.host.runs(MILLWRIGHT, &p.millwright)?;
        let out = self
            .host
            .command(&p.millwright)
            .args(["mem", "hold"])
            .args(args)
            .env("MW_INDUSTRY", INDUSTRY)
            .env("MW_FACTORY", f.name)
            .env("MW_MEMORY", folder.join("memory.db"))
            .output();
        said(p, out, &format!("mem hold {args:?} for {}", f.name))
    }

    /// Every hold that stands in the memory in `folder`.
    fn standing(&self, p: &Programs, folder: &Path) -> Result<Vec<Hold>, String> {
        let all = self.hold(p, folder, &FACTORIES[0], &["list", "all"])?;
        let of = |l: &str| l.split('\t').map(str::to_owned).collect();
        Ok(all.lines().map(of).collect())
    }

    /// Sessions of both factories set holds on 2.2, each on its own factory, and
    /// one on all; one is lifted again.
    pub(super) fn set_on_2_2(&self, old: &Programs) -> Result<Vec<Hold>, String> {
        let [web, api] = &FACTORIES;
        for (f, scope) in [
            (web, "factory"),
            (web, "all"),
            (web, "factory"),
            (api, "factory"),
            (api, "issues:4"),
        ] {
            let (lifts, text) = (
                format!("the {} is done", f.word),
                format!("{}, a hold on {scope}", f.word),
            );
            self.hold(
                old,
                &self.shared,
                f,
                &["add", scope, "alice", &lifts, &text],
            )?;
        }
        self.hold(old, &self.shared, web, &["lift", "3", "alice"])?;
        let all = self.standing(old, &self.shared)?;
        if all.len() != 4 {
            return Err(format!("the shared memory of 2.2 holds {all:?}"));
        }
        self.host
            .said
            .ok("sessions of both factories set holds on 2.2 in the memory they share");
        Ok(all)
    }

    fn give(&self, p: &Programs, f: &Factory) -> Result<Child, String> {
        self.host
            .command(&p.millwright)
            .args(["memory-part", "give", f.name])
            .args([&self.shared, &self.scratch])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", p.millwright.display()))
    }

    fn take(&self, p: &Programs, f: &Factory, from: Stdio) -> Result<Child, String> {
        self.host
            .command(&p.millwright)
            .args(["memory-part", "take", f.name])
            .arg(self.own(f))
            .stdin(from)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", p.millwright.display()))
    }

    /// The approvals' record in the memory folder `of`.
    fn record(of: &Path, f: &Factory) -> PathBuf {
        of.join("approvals").join(INDUSTRY).join(f.name)
    }

    /// `f` has nothing of a part: not in its memory, and no approvals' record.
    fn took_nothing(&self, f: &Factory, after: &str) -> Result<(), String> {
        let record = Self::record(&self.own(f), f);
        if record.exists() {
            return Err(format!("after {after} there is {}", record.display()));
        }
        self.empty(f, after)
    }

    /// The memory of `f` has nothing of a part.
    fn empty(&self, f: &Factory, after: &str) -> Result<(), String> {
        let at = self.own(f).join("memory.db");
        if !at.exists() {
            return Ok(());
        }
        let count = || -> Result<i64, rusqlite::Error> {
            let db = rusqlite::Connection::open(&at)?;
            db.query_row(
                "SELECT (SELECT count(*) FROM sqlite_master WHERE name = 'taken')
                     + (SELECT count(*) FROM holds)",
                [],
                |r| r.get(0),
            )
        };
        match count() {
            Ok(0) => Ok(()),
            now => Err(format!(
                "after {after} the memory of {} has {now:?} of a part that did not come whole",
                f.name
            )),
        }
    }

    /// The parting is killed at each of its two ends: first the program that
    /// gives, with half of the part given, and then the one that takes, with all
    /// but the last byte of it taken. No factory has a part of its part. The one
    /// that takes is then killed before its commit too, for the first factory
    /// alone, so the other's part goes later to where there is no memory.
    pub(super) fn parting_cut(&self, new: &Programs) -> Result<(), String> {
        let io = |e: std::io::Error| format!("a parting that is cut: {e}");
        for f in &FACTORIES {
            let mut give = self.give(new, f)?;
            let mut out = BufReader::new(give.stdout.take().ok_or("give has no output")?);
            let mut head = String::new();
            out.read_line(&mut head).map_err(io)?;
            let whole: usize = head
                .trim()
                .parse()
                .map_err(|_| format!("give begins with {head:?}, not with a length"))?;
            let mut part = vec![0; whole / 2];
            out.read_exact(&mut part).map_err(io)?;
            killed(&mut give, "gives")?;

            let mut take = self.take(new, f, Stdio::piped())?;
            let mut to = take.stdin.take().ok_or("take has no input")?;
            // It may be gone before all is written, as it is when it refuses.
            let _ = to
                .write_all(head.as_bytes())
                .and_then(|()| to.write_all(&part));
            drop(to);
            let done = take.wait_with_output().map_err(io)?;
            let why = String::from_utf8_lossy(&done.stderr).into_owned();
            if done.status.success() || !why.contains("the part did not come whole") {
                return Err(format!(
                    "half of a part of {whole} bytes is not refused as one that did not come \
                     whole: take for {} ends with {} and says {why:?}",
                    f.name, done.status
                ));
            }
            self.took_nothing(f, "a give that was killed")?;

            let give = self.give(new, f)?.wait_with_output().map_err(io)?;
            let (_, most) = give.stdout.split_last().ok_or("give gave nothing")?;
            let mut take = self.take(new, f, Stdio::piped())?;
            let mut to = take.stdin.take().ok_or("take has no input")?;
            to.write_all(most).map_err(io)?;
            to.flush().map_err(io)?;
            killed(&mut take, "takes")?;
            drop(to);
            self.took_nothing(f, "a take that was killed")?;
            if f.name == FACTORIES[0].name {
                self.commit_cut(new, f, &give.stdout)?;
            }
        }
        self.host.said.ok(
            "the parting of the memory is killed at the end that gives and at the end that takes: \
             half a part is refused, and no factory has any of it; killed before its commit, with \
             all written, the end that takes leaves nothing in the memory",
        );
        Ok(())
    }

    /// The program that takes the whole `part` for `f` is killed when it has
    /// written all and committed nothing: a reader of that memory keeps it from
    /// its commit, and the approvals' record is what it writes last before that.
    fn commit_cut(&self, new: &Programs, f: &Factory, part: &[u8]) -> Result<(), String> {
        self.standing(new, &self.own(f))?; // Makes the memory.
        let at = self.own(f).join("memory.db");
        let sql = |e: rusqlite::Error| format!("{}: {e}", at.display());
        let reader = rusqlite::Connection::open(&at).map_err(sql)?;
        reader
            .execute_batch("BEGIN; SELECT count(*) FROM holds")
            .map_err(sql)?;
        let io = |e: std::io::Error| format!("a take that is cut: {e}");
        let mut take = self.take(new, f, Stdio::piped())?;
        let mut to = take.stdin.take().ok_or("take has no input")?;
        to.write_all(part).map_err(io)?;
        drop(to);
        let record = Self::record(&self.own(f), f);
        let end = Instant::now() + WITHIN;
        while !record.exists() {
            if let Some(ended) = take.try_wait().map_err(io)? {
                return Err(format!(
                    "take for {} ended with {ended} before it had written all: it commits \
                     something before the rest",
                    f.name
                ));
            }
            if Instant::now() > end {
                return Err(format!("take for {} does not come to its commit", f.name));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        killed(&mut take, "takes")?;
        drop(reader);
        self.empty(f, "a take that was killed before its commit")
    }

    /// The parting for `f`, as `workshop create` runs it, whole.
    fn part(&self, new: &Programs, f: &Factory) -> Result<(), String> {
        let mut give = self.give(new, f)?;
        let from = give.stdout.take().ok_or("give has no output")?;
        let take = self.take(new, f, from.into())?.wait_with_output();
        said(new, take, &format!("memory-part take for {}", f.name))?;
        let give = give.wait_with_output();
        said(new, give, &format!("memory-part give for {}", f.name))?;
        Ok(())
    }

    /// Each factory has its part of `shared`, whole: its own holds word for word,
    /// and of another factory's that covers it that it holds. A second run adds
    /// nothing. Then a hold is set in each.
    pub(super) fn parted(&self, new: &Programs, shared: &[Hold]) -> Result<Vec<Vec<Hold>>, String> {
        let before = self.shared_as_it_is()?;
        let mut owned = Vec::new();
        for f in &FACTORIES {
            let want: Vec<Hold> = shared.iter().filter_map(|h| part_of(f, h)).collect();
            for run in ["the parting", "a second parting"] {
                self.part(new, f)?;
                self.holds_are(new, f, &want, run)?;
            }
            let record = PathBuf::from("approvals").join(INDUSTRY).join(f.name);
            let (was, is) = (self.shared.join(&record), self.own(f).join(&record));
            if std::fs::read(&was).ok() != std::fs::read(&is).ok() {
                return Err(format!("{} is not {}", is.display(), was.display()));
            }
            let text = format!("{}, a hold on this tree", f.word);
            let add = ["add", "factory", "alice", "the owner agrees", &text];
            self.hold(new, &self.own(f), f, &add)?;
            owned.push(self.standing(new, &self.own(f))?);
        }
        if self.shared_as_it_is()? != before {
            return Err("the parting changed the memory that the sessions shared".to_owned());
        }
        self.host.said.ok(
            "each factory's own memory has its holds of 2.2 whole, those of the other only as \
             \"ask the owner\" where they hold it, and its approvals' record; a second parting \
             adds nothing",
        );
        Ok(owned)
    }

    /// Before the way back this tree's `memory-part holds` says every hold that
    /// stands. 2.2 has the shared memory as it was at the upgrade (deploy/README.md,
    /// "Holds on the way back to 2.2"), and sets one there for each factory.
    pub(super) fn set_on_the_way_back(
        &self,
        old: &Programs,
        new: &Programs,
        shared: &[Hold],
        owned: &[Vec<Hold>],
    ) -> Result<Vec<Hold>, String> {
        for (f, holds) in FACTORIES.iter().zip(owned) {
            let out = self
                .host
                .command(&new.millwright)
                .args(["memory-part", "holds"])
                .arg(self.own(f))
                .output();
            let printed = said(new, out, "memory-part holds")?;
            let want: String = holds.iter().map(|h| in_words(h) + "\n").collect();
            if printed != want {
                return Err(format!(
                    "before the way back {} is told of the holds\n{printed}where these stand:\n\
                     {want}",
                    f.name
                ));
            }
        }
        let now = self.standing(old, &self.shared)?;
        if now != shared {
            return Err(format!(
                "back on 2.2 the shared memory holds {now:?}, where {shared:?} held at the upgrade"
            ));
        }
        for (f, scope) in FACTORIES.iter().zip(["factory", "all"]) {
            let text = format!("{}, a hold on the way back", f.word);
            let add = ["add", scope, "alice", "the owner agrees", &text];
            self.hold(old, &self.shared, f, &add)?;
        }
        self.host.said.ok(
            "this tree says every hold that stands before the way back; 2.2 has the shared memory \
             as it was at the upgrade, and sets a hold for each factory",
        );
        self.host.said.line(
            "     a hold that was set on this tree is not on 2.2: deploy/README.md, \"Holds on the \
             way back to 2.2\"",
        );
        Ok(self.standing(old, &self.shared)?.split_off(shared.len()))
    }

    /// The holds `late`, set on 2.2 on the way back, are added once to each
    /// memory they hold, and those that `owned` it stand once, as they were.
    pub(super) fn parted_again(
        &self,
        new: &Programs,
        owned: &[Vec<Hold>],
        late: &[Hold],
    ) -> Result<(), String> {
        for (f, had) in FACTORIES.iter().zip(owned) {
            let mut want = had.clone();
            for hold in late.iter().filter_map(|h| part_of(f, h)) {
                let last: u64 = want
                    .last()
                    .and_then(|h| h[0].parse().ok())
                    .ok_or("a hold without a number")?;
                want.push([vec![(last + 1).to_string()], hold[1..].to_vec()].concat());
            }
            for run in ["the parting", "a second parting"] {
                self.part(new, f)?;
                self.holds_are(new, f, &want, &format!("{run} after the way back"))?;
            }
        }
        self.host.said.ok(
            "each factory's memory has the holds set on 2.2 on the way back added, once, and those \
             of before once and as they were",
        );
        Ok(())
    }

    /// Each factory's own memory holds what it `had`, whole, and a session sets one
    /// hold more there by `p`, with `words` in it.
    pub(in crate::hop) fn goes_on(
        &self,
        p: &Programs,
        had: &[Vec<Hold>],
        words: &str,
    ) -> Result<Vec<Vec<Hold>>, String> {
        let before = had.first().map_or(0, Vec::len);
        let mut owned = Vec::new();
        for (f, had) in FACTORIES.iter().zip(had) {
            let own = self.own(f);
            self.holds_are(p, f, had, &format!("the start of {}", p.name))?;
            let text = format!("{}, a hold {words}", f.word);
            let add = ["add", "factory", "alice", "the owner agrees", &text];
            self.hold(p, &own, f, &add)?;
            let now = self.standing(p, &own)?;
            if now.len() != had.len() + 1 || now[..had.len()] != had[..] {
                return Err(format!(
                    "after one more hold by {} the memory of {} holds\n{}\nwhere it had\n{}",
                    p.name,
                    f.name,
                    printed(&now),
                    printed(had)
                ));
            }
            owned.push(now);
        }
        self.host.said.ok(&format!(
            "each factory's own memory has its holds of before by {}, {before} of them, whole, \
             once and in order, and takes one more",
            p.name
        ));
        Ok(owned)
    }

    fn holds_are(
        &self,
        new: &Programs,
        f: &Factory,
        want: &[Hold],
        after: &str,
    ) -> Result<(), String> {
        let now = self.standing(new, &self.own(f))?;
        for hold in &now {
            f.alone("a hold in the memory", &hold.join(" "))?;
        }
        if now != want {
            return Err(format!(
                "after {after} the memory of {} holds\n{}\nwhere these are its holds:\n{}",
                f.name,
                printed(&now),
                printed(want)
            ));
        }
        Ok(())
    }

    /// The shared memory's own file, by its bytes.
    fn shared_as_it_is(&self) -> Result<String, String> {
        let at = self.shared.join("memory.db");
        let bytes = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        Ok(hex(&bytes))
    }
}

/// What `f` is given of a hold in the shared memory: nothing of one that does
/// not hold it.
fn part_of(f: &Factory, hold: &Hold) -> Option<Hold> {
    let mut hold = hold.clone();
    if hold[2] != "all" && hold[3] != f.name {
        return None;
    }
    if !hold[7].contains(f.word) {
        for (field, says) in [(5, ANOTHER), (6, ASK), (7, ASK)] {
            says.clone_into(&mut hold[field]);
        }
    }
    Some(hold)
}

/// A hold as `memory-part holds` says it to a person.
fn in_words(hold: &Hold) -> String {
    let on = match hold[2].as_str() {
        "issues" => format!("issues {}", hold[4]),
        "factory" => hold[3].clone(),
        _ => "all".to_owned(),
    };
    format!(
        "hold {} on {on}, set by {}, until {}: {}",
        hold[0], hold[5], hold[6], hold[7]
    )
}

fn printed(holds: &[Hold]) -> String {
    let lines: Vec<String> = holds
        .iter()
        .map(|h| format!("  {}", h.join(" | ")))
        .collect();
    lines.join("\n")
}

/// Kills the program of the parting that `does` its part, which must be at it.
fn killed(program: &mut Child, does: &str) -> Result<(), String> {
    let io = |e: std::io::Error| format!("the program that {does}: {e}");
    if let Some(ended) = program.try_wait().map_err(io)? {
        return Err(format!(
            "the program that {does} ended with {ended} before it was killed"
        ));
    }
    program.kill().and_then(|()| program.wait()).map_err(io)?;
    Ok(())
}

fn made(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))
}

/// What a program printed, where it ended well.
fn said(p: &Programs, out: std::io::Result<Output>, what: &str) -> Result<String, String> {
    let out = out.map_err(|e| format!("{}: {e}", p.millwright.display()))?;
    if !out.status.success() {
        return Err(format!(
            "{what} by {} ends with {}: {}",
            p.name,
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A factory is given its own holds word for word, another's that covers it
    /// without its words, and no hold that is not on it.
    #[test]
    fn a_factory_is_given_what_holds_it_and_no_other_words() {
        let [web, api] = &FACTORIES;
        let hold = |scope: &str, on: &str| -> Hold {
            ["7", "at", scope, on, "-", "alice", "later", "marmalade"]
                .map(str::to_owned)
                .to_vec()
        };
        let (own, all) = (hold("factory", web.name), hold("all", "-"));
        assert_eq!(part_of(web, &own), Some(own.clone()));
        assert_eq!(part_of(web, &all), Some(all.clone()));
        assert_eq!(part_of(api, &own), None);
        let told = part_of(api, &all).unwrap();
        assert_eq!(told[..5], all[..5]);
        assert_eq!(told[5..], [ANOTHER, ASK, ASK]);
        assert_eq!(
            in_words(&own),
            "hold 7 on acme-web, set by alice, until later: marmalade"
        );
    }
}
