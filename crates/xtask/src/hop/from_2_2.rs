//! The hop from 2.2: the released 2.2 programs run a made-up host with two
//! factories, this tree's programs go on from its state, 2.2's go on from
//! theirs, and this tree's once more.
//!
//! This is NOT the whole upgrade. `industry upgrade` itself, the users of the
//! sessions, systemd, Caddy and the workshop's container are not in it, only
//! what [`super::units`] has in their place, and neither is a factory that runs.
//! What is in it is what the two releases' programs make of the same files: the
//! loop's state, the workshop's store and the millwright's memories.
//!
//! The host is the one of the hop from 2.1 ([`super::host`]) with the settings
//! of `tests/fixtures/hop-from-2.2`. Both releases ask the same made-up adapter
//! host, which keeps what is written there. One factory has a private
//! repository and one a public one. The parts, in order:
//! - A, 2.2 writes: the loop's state; and in each factory's chat lines, a
//!   sender's message with its answer, a pin, and on a ticket a message and a
//!   press; and in the memory that the sessions share, holds.
//! - B, this tree is cut: its workshop is killed with SIGKILL in its first
//!   start on that store, where the store has some of its new tables and not
//!   all, and the parting of the memory is killed at each of its two ends.
//! - C, this tree goes on: each factory has what is its own and nothing of the
//!   other's. The page and a sender write rows into each table that 2.2 does
//!   not know, and the workshop is killed with a message unanswered. Its sockets
//!   and the Interface's program go on, and the next workshop answers there.
//! - D, back: 2.2 goes on from that store and from the memory that the
//!   sessions shared, and writes.
//! - E, forward again: every line of A, C and D is there once and in order,
//!   the hold set in D is added, and those of before stand once.
//!
//! Lines are compared whole, with their numbers and times, and so are holds.
//!
//! Not covered, beside the above, and so not a word against a run that passes:
//! - The parting of the memory is run as `workshop create` runs it, one program
//!   that gives and one that takes, but both as the one user of this run. Who
//!   may read whose memory is not asked.
//! - The holds are set by the program that a session runs, `industry-millwright
//!   mem`, not by a session, since pi is a stand-in here. The approvals' record
//!   is written by hand. Of a memory the holds and that record are compared,
//!   not its cases, lessons and other tables.
//! - A cut is made at one place each: the store's between its first new table
//!   and its last; the memory's with half of the part given, with all of it but
//!   the last byte taken, and, for one factory, with all of it written and
//!   nothing committed. The approvals' record is a file and written before
//!   that commit, so it is there after that last cut.
//! - Of the store's rows that no page asked here draws, the sessions' shifts
//!   and the steps of a ticket's history are compared. The cursor, the waits,
//!   the guard's holds and what is pending are not.
//! - The stand-in pi says the same words each time, so a reply that a start
//!   says once more, with the time of that start, is not seen. An answer is
//!   asked for in its own factory alone, not whether the other gives it too.
//! - What a page looks like, and the files it names: the hop from 2.1 asks that.
//!   Here an address is asked for its status, its kind, whether it tells of the
//!   factory, and for words that are the other factory's or a signed-in
//!   person's.
//! - A sign-in, which neither release keeps over a restart: a person signs in
//!   anew at each start.
//! - What a stream says, and a ticket's logbook, which is the code host's.

mod memory;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt::Display;
use std::path::Path;
use std::time::{Duration, Instant};

use hyper::header;
use mcp::FactoryTool;
use serde::Serialize;
use serde_json::{Value, json};
use testing::fake_mcp;

use super::browser::{
    Answer, Browser, CAN_START, CHAT, LANDING, Lines, NEEDS_APPROVAL, Queue, decoded, differing,
    texts,
};
use super::fake_adapter;
use super::fake_github::LOGIN;
use super::host::{Host, Programs, Said, Served, Tree, WITHIN, json_of, new_lines};
use super::units::Units;
use memory::Memory;

/// The settings of a host on 2.2, which it still has on 2.3.
const FIXTURE: &str = "crates/xtask/tests/fixtures/hop-from-2.2";
/// The sender of the settings, and the key [`Host::new`] gives it.
const SENDER_KEY: &str = "not-a-real-sender-key";
/// What the stand-in pi answers.
const REPLY: &str = "It printed `hello-from-shell`.";
/// A text the stand-in pi answers only when it is told to go on.
const UNANSWERED: &str = "wait-for-go";

/// A factory of the host.
pub(super) struct Factory {
    pub(super) name: &'static str,
    repo: &'static str,
    private: bool,
    issue: u64,
    title: &'static str,
    /// Stands in all that is said in this factory's chat and in its memory, and
    /// nowhere in the other's.
    word: &'static str,
    /// Stands in all that is pressed on its ticket, which goes to the code host
    /// and, for a public repository, onto a page anybody reads.
    pressed: &'static str,
}

pub(super) const FACTORIES: [Factory; 2] = [
    Factory {
        name: "acme-web",
        repo: "acme/acme-web",
        private: true,
        issue: 9,
        title: "Fix the map",
        word: "marmalade",
        pressed: "quince",
    },
    Factory {
        name: "acme-api",
        repo: "acme/acme-api",
        private: false,
        issue: 4,
        title: "Sort the list",
        word: "gooseberry",
        pressed: "medlar",
    },
];

/// What is said to people who are signed in alone.
const KEPT_BACK: [&str; 4] = ["marmalade", "gooseberry", "quince", "hello-from-shell"];

/// The addresses asked for signed in and signed out: `{f}` is the factory and
/// `{n}` its ticket.
const ASKED: [(&str, &str); 14] = [
    (LANDING, "/"),
    (LANDING, "/factory/{f}"),
    (LANDING, "/factory/{f}/milestones"),
    (LANDING, "/factory/{f}/releases"),
    (LANDING, "/factory/{f}/usage.json"),
    (LANDING, "/f/{f}/t/{n}"),
    (LANDING, "/api/{f}/ticket/{n}"),
    (CHAT, "/"),
    (CHAT, "/api/factories"),
    (CHAT, "/{f}/ticket/{n}"),
    (CHAT, "/api/{f}/ticket/{n}"),
    (CHAT, "/api/{f}/lines?after=0"),
    (CHAT, "/api/{f}/queue"),
    (CHAT, "/api/{f}/waits"),
];

/// What this tree's `settings check` says of the settings and 2.2's does not.
/// The order is the one the notes are said in.
pub(super) const NEW_LINES: [&str; 2] = [
    "industry: industry.toml: [fleet] is ignored, since 2.4 has no industry-fleet; take it out of \
     the settings repository once no host that shares it runs industry 2.3.x",
    "industry: industry.toml: [workshop] vision_model is ignored, since 2.3 has no chat about a \
     ticket; take it out of the settings repository once no host that shares it runs industry \
     2.2.x",
];

/// Where the contract tells of each of [`NEW_LINES`].
const TOLD: [&str; 2] = [
    "[fleet] is ignored: docs/contract.md, \"industry-fleet is removed\"",
    "[workshop] vision_model is ignored: docs/contract.md, \"The chat about a ticket is \
     removed\"",
];

/// The tables of this tree's store that 2.2's does not have.
const NEW_TABLES: [&str; 3] = ["not_answered", "said_keys", "sent_keys"];

/// The hop, one line for each thing that held; Err names the first that did
/// not, since what comes after stands on it.
pub(super) fn run(
    root: &Path,
    tag: &str,
    tarball: &[u8],
    scratch: &Path,
    tree: &Tree,
    said: &Said,
) -> Result<(), String> {
    let old = Programs::unpacked(tag, tarball, &scratch.join("old"), false)?;
    let new = tree.programs(root)?;
    on_a_host(root, On::V2_2, &old, scratch, said, async |w, memory| {
        parts(w, memory, &old, &new).await
    })
}

/// The parts of a hop `from` the programs `old` to this tree and back, on the
/// made-up host with the two factories, of which neither the settings nor the
/// secrets may change by it.
pub(super) fn on_a_host(
    root: &Path,
    from: On,
    old: &Programs,
    scratch: &Path,
    said: &Said,
    parts: impl AsyncFnOnce(&mut Walk<'_>, &Memory<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let hop = async {
        let adapter = fake_adapter::start(&FACTORIES.map(|f| fake_adapter::Repo {
            name: f.repo,
            private: f.private,
            issue: f.issue,
            title: f.title,
        }));
        let factory = fake_mcp::start(
            fake_mcp::Script::default()
                .tool(
                    FactoryTool::Status.name(),
                    json!({"status": "pass", "cycles": []}),
                )
                .tool(
                    FactoryTool::Events.name(),
                    json!({"events": [], "next": "c1"}),
                ),
        );
        let names = FACTORIES.map(|f| f.name);
        let dir = scratch.join("host");
        let host = Host::new(root, &dir, FIXTURE, &names, &factory.url, said)?;
        let given = host.given()?;
        let memory = Memory::new(&host)?;
        let mut w = Walk {
            host: &host,
            from,
            asks: adapter.args(),
            kept: FACTORIES.iter().map(Kept::of).collect(),
            rows: BTreeSet::new(),
            standing: None,
        };
        parts(&mut w, &memory).await?;

        let after = host.given()?;
        if given != after {
            let changed: BTreeSet<_> = given
                .iter()
                .chain(&after)
                .filter(|(p, _)| given.get(*p) != after.get(*p))
                .map(|(p, _)| p.display().to_string())
                .collect();
            return Err(format!("settings or secrets changed: {changed:?}"));
        }
        said.ok("no settings file and no secret was written, added or taken away");
        Ok(())
    };
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("the runtime: {e}"))?;
    rt.block_on(hop)
        .map_err(|why| format!("FAIL from {} to this tree and back: {why}", old.name))
}

async fn parts(
    w: &mut Walk<'_>,
    memory: &Memory<'_>,
    old: &Programs,
    new: &Programs,
) -> Result<(), String> {
    let host = w.host;
    let said = &host.said;
    new.differ_from(old)?;
    said.line("     A, on 2.2:");
    settings_read(host, old, new, &NEW_LINES)?;
    let looped = host.loop_wrote(old, FACTORIES[0].name)?;
    w.on_2_2(old, "said on 2.2").await?;
    let shared = memory.set_on_2_2(old)?;
    host.ran(old, new)?;

    said.line("     B, this tree, cut:");
    w.first_start_cut(new).await?;
    memory.parting_cut(new)?;

    said.line("     C, this tree goes on:");
    host.loop_read(new, "2.2", &looped)?;
    let looped = host.turn(new)?;
    w.behind_the_program(new, On::Tree, "said on this tree")
        .await?;
    let owned = memory.parted(new, &shared)?;
    host.ran(new, old)?;

    said.line("     D, back on 2.2:");
    host.loop_read(old, "this tree", &looped)?;
    let looped = host.turn(old)?;
    w.on_2_2(old, "said on the way back").await?;
    let late = memory.set_on_the_way_back(old, new, &shared, &owned)?;
    host.ran(old, new)?;

    said.line("     E, this tree again:");
    host.loop_read(new, "2.2 on the way back", &looped)?;
    w.behind_the_program(new, On::Tree, "said forward again")
        .await?;
    memory.parted_again(new, &owned, &late)?;
    host.ran(new, old)
}

impl Factory {
    /// `path` with this factory and its ticket in it.
    fn at(&self, path: &str) -> String {
        path.replace("{f}", self.name)
            .replace("{n}", &self.issue.to_string())
    }

    /// Those of the answers to [`ASKED`] that are not what they are once the
    /// repository and the ticket are read: signed in, each is there and tells of the
    /// factory; signed out, a page does where the repository is public, and what a
    /// page is drawn from never does.
    fn not_read(&self, now: &[(String, Answer)]) -> Vec<String> {
        let read = |at: &str, a: &Answer| {
            let signed = at.ends_with(" signed in");
            let open = signed || !(self.private || at.contains("/api/"));
            (!signed || a.shape.status == 200) && (!at.contains(self.name) || a.shape.tells == open)
        };
        now.iter()
            .filter(|(at, a)| !read(at, a))
            .map(|(at, a)| format!("{at}: {:?}, before all is read", a.shape))
            .collect()
    }

    /// The words that only the other factory has.
    fn others(&self) -> [&'static str; 2] {
        let other = FACTORIES.iter().find(|f| f.name != self.name);
        other.map_or([""; 2], |f| [f.word, f.pressed])
    }

    /// Err when `text`, which is of this factory, has a word of the other's.
    fn alone(&self, what: &str, text: &str) -> Result<(), String> {
        match self.others().iter().find(|w| text.contains(**w)) {
            Some(word) => Err(format!(
                "{what} of {} has {word:?}, which is the other factory's: {text}",
                self.name
            )),
            None => Ok(()),
        }
    }
}

/// `settings check` of both programs takes the settings, and this tree's says
/// `lines`, the first of [`NEW_LINES`], beside what the release's does and nothing
/// else.
pub(super) fn settings_read(
    host: &Host,
    old: &Programs,
    new: &Programs,
    lines: &[&str],
) -> Result<(), String> {
    let settings = host.settings().display().to_string();
    let ask = ["settings", "check", "--repo", &settings];
    let (was, before) = host.industry(old, &ask)?;
    let (now, says) = host.industry(new, &ask)?;
    if (was, now) != (0, 0) || new_lines(&before, &says) != lines {
        return Err(format!(
            "settings check of {} exits {was} and says:\n{before}\nand of this tree {now}:\n{says}\n\
             where these lines are known to be new:\n{}",
            old.name,
            lines.join("\n")
        ));
    }
    host.said.ok(&format!(
        "the settings of {}: settings check passes and says the new lines that are known, {} of \
         them",
        old.name,
        lines.len()
    ));
    for told in &TOLD[..lines.len()] {
        host.said.line(&format!("     {told}"));
    }
    Ok(())
}

/// What the state holds of one factory's chat, as the last workshop left it.
struct Kept {
    f: &'static Factory,
    /// Every row of the chat as the store has it, whole, with its number.
    lines: Lines,
    /// How the page has a line's text drawn, by the line's number.
    html: BTreeMap<i64, Value>,
    /// What a person and a sender said, in order: the kind of the line and its
    /// text. It is all of these kinds that the chat may hold.
    said: Vec<(&'static str, String)>,
    queue: Option<Queue>,
    /// How the queue has the ticket once the last press on it is read.
    stands: &'static str,
    /// The messages and the presses of the ticket's chat, in order.
    thread: Vec<(String, String)>,
    /// The number of each sender's message, and what its sender reads of it.
    answers: Vec<(i64, Value)>,
    /// Those that a restart of this tree left without an answer.
    left: BTreeSet<i64>,
    /// What [`ASKED`] was answered with on the release at first.
    asked: Option<Vec<(String, Answer)>>,
}

impl Kept {
    fn of(f: &'static Factory) -> Kept {
        Kept {
            f,
            lines: Lines { rows: Vec::new() },
            html: BTreeMap::new(),
            said: Vec::new(),
            queue: None,
            stands: CAN_START,
            thread: Vec::new(),
            answers: Vec::new(),
            left: BTreeSet::new(),
            asked: None,
        }
    }

    /// The rows the chat's page has, where they begin with all that were there
    /// and say what was said once and in order. What the page has beside the
    /// store's row is taken off and looked at by itself: `html`, which stays as
    /// it was, and `state`, which a page since 2.3 has on a message in
    /// [`Kept::left`] and on no other.
    async fn shown(&mut self, b: &Browser, on: On) -> Result<Lines, String> {
        let name = self.f.name;
        let mut lines: Lines = b.json(&self.f.at("/api/{f}/lines?after=0")).await?;
        let mut marked = BTreeSet::new();
        for row in &mut lines.rows {
            let seq = row["seq"].as_i64().ok_or("a line without a number")?;
            let of = row.as_object_mut().ok_or("a line that is no object")?;
            let (state, html) = (of.remove("state"), of.remove("html"));
            if let Some(html) = html {
                let was = self.html.entry(seq).or_insert_with(|| html.clone());
                if *was != html {
                    return Err(format!(
                        "the chat of {name} draws line {seq} as {html}, where it was {was}"
                    ));
                }
            }
            if let Some(state) = state {
                if state != "not-answered" {
                    return Err(format!("the chat of {name} has the state {state} on {row}"));
                }
                marked.insert(seq);
            }
        }
        self.follows(&lines)?;
        let left = match on {
            On::V2_2 => BTreeSet::new(),
            On::V2_3 | On::Tree => self.left.clone(),
        };
        if marked != left {
            return Err(format!(
                "the chat of {name} marks {marked:?} as not answered, where {left:?} are"
            ));
        }
        Ok(lines)
    }

    /// Err names the first way in which `now` does not go on from what was kept.
    fn follows(&self, now: &Lines) -> Result<(), String> {
        let name = self.f.name;
        for row in &now.rows {
            self.f.alone("a line of the chat", &row.to_string())?;
        }
        if let Some(lost) = self.lines.rows.iter().find(|l| !now.rows.contains(l)) {
            return Err(format!("the chat of {name} lost the line {lost}"));
        }
        if !now.begins_with(&self.lines) {
            return Err(format!(
                "the chat of {name} does not begin with the lines it had:\n{:?}\nwhere it \
                 had:\n{:?}",
                now.rows, self.lines.rows
            ));
        }
        let said = said_by_people(now);
        let want: Vec<(&str, &str)> = self.said.iter().map(|(k, t)| (*k, t.as_str())).collect();
        if said != want {
            return Err(format!(
                "in the chat of {name} stands {said:?}, where this was said, once each and in \
                 this order: {want:?}"
            ));
        }
        Ok(())
    }

    /// The messages and the presses on the ticket, as its page has them.
    async fn threads(&self, b: &Browser) -> Result<Vec<(String, String)>, String> {
        let ticket: Value = b.json(&self.f.at("/api/{f}/ticket/{n}")).await?;
        self.f.alone("the ticket", &ticket.to_string())?;
        let rows = ticket["chat"].as_array().ok_or("a ticket without a chat")?;
        let of = |r: &Value, k: &str| r[k].as_str().unwrap_or_default().to_owned();
        Ok(rows
            .iter()
            .map(|r| (of(r, "kind"), of(r, "text")))
            .filter(|(kind, _)| kind != "line")
            .collect())
    }

    /// The thread that a page of `on` shows of [`Kept::thread`].
    fn thread_on(&self, on: On) -> Vec<(String, String)> {
        let shows = |kind: &str| on == On::V2_2 || kind == "press";
        let of = self.thread.iter().filter(|(kind, _)| shows(kind));
        of.cloned().collect()
    }

    /// Whether each sender's message has the answer it had. Since 2.3 a workshop
    /// says of one in [`Kept::left`] that it is not answered, and 2.2 that it waits.
    async fn answered(&self, b: &Browser, on: On) -> Result<(), String> {
        for (id, answer) in &self.answers {
            let want = match on {
                On::V2_2 if self.left.contains(id) => &json!({"state": "waiting"}),
                _ => answer,
            };
            let now = self
                .sender(b, "GET", &format!("/{id}"), String::new())
                .await?
                .said;
            if now != *want {
                return Err(format!(
                    "the sender of message {id} to {} reads {now}, where {want} is the answer",
                    self.f.name
                ));
            }
        }
        Ok(())
    }

    /// What the sender of the settings is told: the status and the JSON.
    async fn sender(
        &self,
        b: &Browser,
        method: &str,
        path: &str,
        body: String,
    ) -> Result<Told, String> {
        let key = vec![(header::AUTHORIZATION, format!("Bearer {SENDER_KEY}"))];
        let path = self.f.at("/api/{f}/messages") + path;
        let a = b.ask_with(method, CHAT, &path, key, body).await?;
        Ok(Told {
            status: a.shape.status,
            said: json_of(&String::from_utf8_lossy(&a.body))?,
        })
    }

    /// The number of a message that was taken from the sender just now.
    async fn sent(&self, b: &Browser, body: &impl ToString) -> Result<i64, String> {
        let Told { status, said } = self.sender(b, "POST", "", body.to_string()).await?;
        said["id"]
            .as_i64()
            .filter(|_| status == 202)
            .ok_or_else(|| format!("a message to {} is answered {status} {said}", self.f.name))
    }

    /// Waits until the message `id` has its answer, which is what the sender reads
    /// of it from now on.
    async fn wait_answer(&mut self, b: &Browser, id: i64) -> Result<(), String> {
        let end = Instant::now() + WITHIN;
        loop {
            let now = self
                .sender(b, "GET", &format!("/{id}"), String::new())
                .await?
                .said;
            if now["state"] == "answered" && now["answer"].to_string().contains(REPLY) {
                self.answers.push((id, now));
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("message {id} to {} has {now}", self.f.name));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Waits until `text`, the last thing said, is in the chat with a reply after
    /// it.
    async fn replied(&self, b: &Browser, text: &str) -> Result<(), String> {
        let path = self.f.at("/api/{f}/lines?after=0");
        let what = format!(
            "{text:?} with a reply after it, in the chat of {},",
            self.f.name
        );
        b.until(&what, &path, |l: &Lines| {
            let all = texts(l);
            let at = all.iter().rposition(|t| t == text);
            at.is_some_and(|at| all[at..].iter().any(|t| t == REPLY))
        })
        .await
        .map(drop)
    }

    /// A press on the ticket, of which the page then has `text`.
    async fn press(
        &mut self,
        b: &Browser,
        on: On,
        what: &(impl Serialize + Display),
        text: &str,
    ) -> Result<(), String> {
        b.press(&self.f.at("/api/{f}/ticket/{n}/act"), what).await?;
        self.wrote(b, on, "press", text).await
    }

    /// Pins the ticket in the queue, once that is there.
    async fn pin(&self, b: &Browser) -> Result<(), String> {
        let path = self.f.at("/api/{f}/queue");
        b.until("the queue", &path, |q: &Queue| !q.view.is_null())
            .await?;
        let pin = json!({"kind": "pin", "pin": {"issue": self.f.issue}, "at": 0});
        b.press(&path, &pin).await
    }

    /// Holds the ticket, with `words` in the reason.
    async fn hold(&mut self, b: &Browser, on: On, words: &str) -> Result<(), String> {
        let reason = format!("{} {words}", self.f.pressed);
        let hold = json!({"kind": "hold", "reason": reason});
        self.press(b, on, &hold, &format!("{LOGIN} held this: {reason}"))
            .await?;
        self.stands = NEEDS_APPROVAL;
        Ok(())
    }

    /// Releases the ticket, which is held.
    async fn release(&mut self, b: &Browser, on: On) -> Result<(), String> {
        let release = json!({"kind": "release"});
        self.press(b, on, &release, &format!("{LOGIN} released the hold"))
            .await?;
        self.stands = CAN_START;
        Ok(())
    }

    /// The ticket's chat has one row more, of `kind` with `text`, and
    /// [`Kept::thread`] has it too.
    async fn wrote(&mut self, b: &Browser, on: On, kind: &str, text: &str) -> Result<(), String> {
        self.thread.push((kind.to_owned(), text.to_owned()));
        let (now, want) = (self.threads(b).await?, self.thread_on(on));
        if now == want {
            return Ok(());
        }
        Err(format!(
            "after a {kind} the ticket of {} has {now:?}, where {want:?} was written",
            self.f.name
        ))
    }
}

/// What a sender is answered: the status, and the JSON.
struct Told {
    status: u16,
    said: Value,
}

/// Whose programs are at work.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum On {
    /// Its workshop answers people itself, draws the chat about a ticket, and has
    /// no word for a message that was left without an answer.
    V2_2,
    V2_3,
    Tree,
}

impl On {
    /// The release, in what a hop says.
    fn name(self) -> &'static str {
        match self {
            On::V2_2 => "2.2",
            On::V2_3 => "2.3",
            On::Tree => "this tree",
        }
    }
}

/// What people and senders said in `lines`: the kind of each such line and its
/// text.
fn said_by_people(lines: &Lines) -> Vec<(&str, &str)> {
    lines
        .rows
        .iter()
        .filter_map(|r| Some((r["line"]["kind"].as_str()?, r["line"]["text"].as_str()?)))
        .filter(|(kind, _)| matches!(*kind, "admin" | "sender"))
        .collect()
}

/// The host with what its state holds, from one workshop to the next.
pub(super) struct Walk<'a> {
    pub(super) host: &'a Host,
    /// The release the hop starts from.
    from: On,
    /// How a workshop is told of the made-up adapter host.
    asks: Vec<OsString>,
    kept: Vec<Kept>,
    /// [`Host::rows`] when a workshop was last down.
    rows: BTreeSet<String>,
    /// In the hop from 2.3, whose upgrade leaves them as they are, the sockets that
    /// the last workshop and its program had, and the cookies of a person who was
    /// signed in there.
    standing: Option<(Units, BTreeMap<String, String>)>,
}

impl Walk<'_> {
    /// The workshop of `p` at work, and a person signed in there.
    async fn opened(&mut self, p: &Programs) -> Result<(Served, Browser), String> {
        let served = match self.standing.take() {
            Some((units, jar)) => self.taken_over(p, units, jar).await?,
            None => self.host.serve(p, &self.asks).await?,
        };
        self.signed_in(p, served).await
    }

    /// The workshop and the program of `p` on the sockets of those before them. A
    /// person who asks while neither runs waits there, and is answered as somebody
    /// who is not signed in, since a sign-in ends with its workshop.
    async fn taken_over(
        &self,
        p: &Programs,
        units: Units,
        jar: BTreeMap<String, String>,
    ) -> Result<Served, String> {
        const AT: &str = "/api/factories";
        let mut b = self.host.browser(p);
        b.jar = jar;
        let (waited, served) = tokio::join!(
            b.get(CHAT, AT, true),
            self.host.serve_with(p, &self.asks, Some(units))
        );
        let (served, waited) = (served?, waited?);
        let out = b.get(CHAT, AT, false).await?;
        if waited.shape != out.shape || waited.body != out.body || out.shape.status != 401 {
            return Err(format!(
                "who asked {AT} with a sign-in of before while {} took over is answered {:?}, and \
                 somebody who is not signed in {:?}",
                p.name, waited.shape, out.shape
            ));
        }
        self.host.said.ok(&format!(
            "{} has the sockets that were there: who asked while nobody ran is answered by it, and \
             has to sign in anew",
            p.name
        ));
        Ok(served)
    }

    /// A person signed in at `served`, a workshop of `p`.
    async fn signed_in(&self, p: &Programs, served: Served) -> Result<(Served, Browser), String> {
        // A session may be told of a message that was left: it goes on.
        served.goes_on()?;
        let mut b = self.host.browser(p);
        b.kept_back = &KEPT_BACK;
        b.sign_in().await?;
        Ok((served, b))
    }

    /// Each factory's chat has what it had: the lines, the pin, the ticket's
    /// chat and the answers to senders, and nothing of the other's.
    async fn all_there(&mut self, b: &Browser, on: On, since: i64) -> Result<(), String> {
        for k in &mut self.kept {
            let name = k.f.name;
            let lines = k.shown(b, on).await?;
            let old = |r: &&Value| r["line"]["at"].as_i64().is_none_or(|at| at < since);
            if let Some(row) = lines.rows[k.lines.rows.len()..].iter().find(old) {
                return Err(format!(
                    "the chat of {name} has {row} after its lines, which nobody said since"
                ));
            }
            if let Some(queue) = &k.queue {
                b.until(
                    &format!("the queue of {name} as it was, {queue:?},"),
                    &k.f.at("/api/{f}/queue"),
                    |q: &Queue| q == queue,
                )
                .await?;
            }
            let (thread, had) = (k.threads(b).await?, k.thread_on(on));
            if thread != had {
                return Err(format!(
                    "the ticket of {name} has {thread:?}, where it had {had:?}"
                ));
            }
            k.answered(b, on).await?;
        }
        Ok(())
    }

    /// The addresses of each factory answer as they did on the release at first, whichever
    /// programs are at work. Nothing said to a person
    /// signed in is in an answer to somebody who is not
    /// ([`Browser::kept_back`]), and nothing of the one factory in one of the
    /// other.
    async fn addresses(&mut self, b: &Browser, on: On) -> Result<(), String> {
        let first = self.kept.iter().any(|k| k.asked.is_none());
        let from = self.from.name();
        for k in &mut self.kept {
            let f = k.f;
            let asked = ASKED.map(|(host, path)| (host, f.at(path)));
            let end = Instant::now() + WITHIN;
            // Some answers wait on a first read of the code host or the gate, so those
            // of the release are kept once each is what it is after that.
            loop {
                b.the_chat_is_shut(f.name).await?;
                let now = b.answers(f.name, &asked).await?;
                for (at, a) in now.iter().filter(|(at, _)| at.contains(f.name)) {
                    f.alone(at, &decoded(&String::from_utf8_lossy(&a.body)))?;
                }
                let differ = match &k.asked {
                    Some(before) => differing(before, &now, &[], from, Clone::clone),
                    None => f.not_read(&now),
                };
                if differ.is_empty() {
                    k.asked.get_or_insert(now);
                    break;
                }
                if Instant::now() > end {
                    return Err(format!(
                        "an address answers otherwise than on {from}:\n{}",
                        differ.join("\n")
                    ));
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
        if on != On::V2_2 && !first {
            self.host.said.ok(&format!(
                "{} addresses of each factory, signed in and signed out, are answered as on {from}, \
                 nothing said to a person signed in is in an answer to somebody who is not, and \
                 the chats are for people who are signed in",
                ASKED.len()
            ));
        }
        Ok(())
    }

    /// What the pages have now is what has to be there after the next start. The
    /// queue is kept once it has the ticket as the last press left it.
    async fn keeps(&mut self, b: &Browser, on: On) -> Result<(), String> {
        for k in &mut self.kept {
            k.lines = k.shown(b, on).await?;
            let what = format!("the ticket of {} at {} in the queue", k.f.name, k.stands);
            let path = k.f.at("/api/{f}/queue");
            let queue = b.until(&what, &path, |q: &Queue| q.has(k.f.issue, k.stands));
            k.queue = Some(queue.await?);
        }
        Ok(())
    }

    /// The lines the store has once the workshop is down, where a session's end
    /// may have added to those the pages had, and its other rows, of which none
    /// goes away.
    fn down(&mut self) -> Result<(), String> {
        let db = self.host.store()?;
        for k in &mut self.kept {
            let lines = lines_of(&db, k.f.name).map_err(|e| format!("the store's lines: {e}"))?;
            k.follows(&lines)?;
            k.lines = lines;
        }
        let rows = self.host.rows()?;
        let lost: Vec<_> = self.rows.difference(&rows).collect();
        if !lost.is_empty() {
            return Err(format!("the store has lost {lost:?}"));
        }
        self.rows = rows;
        Ok(())
    }

    /// This tree's workshop is killed with SIGKILL in its first start on the
    /// store of 2.2, when that has some of [`NEW_TABLES`] and not all: the run
    /// takes the store's write lock between two of them, so the start waits
    /// there. Where a start was faster it is made again on the store as it was.
    async fn first_start_cut(&mut self, new: &Programs) -> Result<(), String> {
        const TRIES: usize = 50;
        let said = |e: rusqlite::Error| format!("the workshop's store: {e}");
        let state = self.host.dir.join("state/workshop");
        let kept = self.host.dir.join("before-the-cut");
        std::fs::create_dir(&kept).map_err(|e| format!("{}: {e}", kept.display()))?;
        store_files(&state, &kept)?;
        // The sockets and the Interface's program are there at every start, and
        // the program finds nobody who answers it.
        let mut units = Units::new(self.host).await?;
        for _ in 0..TRIES {
            let db = self.host.store()?;
            db.busy_timeout(Duration::ZERO).map_err(said)?;
            if new_tables(&db).map_err(said)? != 0 {
                return Err("2.2's store has a table that is new in this tree".to_owned());
            }
            let (mut child, _) = self.host.start(new, &self.asks, Some(&mut units))?;
            let end = Instant::now() + WITHIN;
            let made = loop {
                if Instant::now() > end {
                    return Err("this tree's workshop makes no new table".to_owned());
                }
                if db.execute_batch("BEGIN IMMEDIATE").is_err() {
                    continue; // The workshop writes.
                }
                let made = new_tables(&db).map_err(said)?;
                if made > 0 {
                    break made;
                }
                db.execute_batch("ROLLBACK").map_err(said)?;
                std::thread::yield_now();
            };
            units.kill_workshop(&mut child).await?;
            db.execute_batch("ROLLBACK").map_err(said)?;
            drop(db);
            if made < NEW_TABLES.len() {
                units.settings_are_as_given()?;
                self.down()?;
                self.host.said.ok(
                    "this tree's workshop is killed in its first start with only some of its new \
                     tables made, and every line of 2.2 is in the store",
                );
                return Ok(());
            }
            store_files(&kept, &state)?;
        }
        Err(format!(
            "in {TRIES} starts none was cut between two of the new tables"
        ))
    }

    /// The store has the tables, and each table the columns, of a store that
    /// this tree makes new.
    fn same_tables(&self) -> Result<(), String> {
        let at = self.host.dir.join("a-new-store.db");
        let said = |e: rusqlite::Error| format!("the workshop's store: {e}");
        drop(workshop_sync::Store::open(&at)?);
        let fresh = rusqlite::Connection::open(&at).map_err(said)?;
        let (now, want) = (
            columns(&self.host.store()?).map_err(said)?,
            columns(&fresh).map_err(said)?,
        );
        let missing: Vec<_> = want.difference(&now).collect();
        let more: Vec<_> = now.difference(&want).collect();
        if missing.is_empty() && more.is_empty() {
            return Ok(());
        }
        Err(format!(
            "after a cut first start the store lacks {missing:?} of a new one and has {more:?} \
             beside it"
        ))
    }

    /// Each of [`NEW_TABLES`] has rows of both factories.
    fn new_rows(&self) -> Result<(), String> {
        let db = self.host.store()?;
        for table in NEW_TABLES {
            for f in &FACTORIES {
                let ask = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE factory = ?1)");
                let there: Result<bool, _> = db.query_row(&ask, [f.name], |r| r.get(0));
                if !there.map_err(|e| format!("{table}: {e}"))? {
                    return Err(format!("{table} has no row of {}", f.name));
                }
            }
        }
        Ok(())
    }

    /// 2.2's workshop on the state, however many went before: all is there, and
    /// more is said in each factory's chat, with `words`.
    async fn on_2_2(&mut self, old: &Programs, words: &str) -> Result<(), String> {
        let on = On::V2_2;
        let since = now();
        let (served, b) = self.opened(old).await?;
        let back = self.kept.iter().any(|k| !k.lines.rows.is_empty());
        self.all_there(&b, on, since).await?;
        if back {
            self.host.said.ok(
                "2.2 starts on the store of this tree, with rows in the tables it does not know, \
                 and has every line of before, whole and in order, the pins, the tickets' chats \
                 and the answers to senders, each factory its own",
            );
            self.host.said.line(
                "     a message that a restart left without an answer waits on 2.2, and this tree \
                 says it is not answered: docs/contract.md, \"A sender's message that a restart \
                 left\"",
            );
        }
        for k in &mut self.kept {
            let f = k.f;
            if !back {
                k.pin(&b).await?;
            }
            let text = format!("{}, a person {words}", f.word);
            b.press(&f.at("/api/{f}/say"), &json!({"text": text}))
                .await?;
            k.said.push(("admin", text.clone()));
            k.replied(&b, &text).await?;

            let text = format!("{}, a sender {words}", f.word);
            let id = k.sent(&b, &json!({"text": text})).await?;
            k.said.push(("sender", text));
            k.wait_answer(&b, id).await?;

            let text = format!("{}, on the ticket {words}", f.word);
            b.press(&f.at("/api/{f}/ticket/{n}/say"), &json!({"text": text}))
                .await?;
            k.wrote(&b, on, "say", &text).await?;
            k.hold(&b, on, words).await?;

            if back {
                let keyed = json!({"key": "k-back", "message": "with a key"});
                let Told {
                    status,
                    said: refused,
                } = k.sender(&b, "POST", "", keyed.to_string()).await?;
                if status != 400 || refused["title"] != "the message has no text" {
                    return Err(format!(
                        "2.2 answers a message with a key {status} {refused}, where it is known to \
                         refuse it with 400: the message has no text"
                    ));
                }
            }
        }
        if back {
            self.host.said.ok(
                "2.2 takes new lines, a sender's message, a ticket's message and a press in each \
                 factory",
            );
            self.host.said.line(
                "     a sender's message with a key is refused on 2.2 with 400, nothing kept: \
                 docs/contract.md, \"A sender's message has a key\"",
            );
        } else {
            self.host.said.ok(
                "a person signs in on 2.2 and talks in each factory's chat, pins its ticket, and \
                 writes and presses there; a sender's message is answered",
            );
        }
        self.addresses(&b, on).await?;
        self.keeps(&b, on).await?;
        served.stop(old).await?;
        self.down()
    }

    /// The workshop of `p`, which is one since 2.3, on the state, behind the
    /// Interface's program: all is there, and more is written in
    /// each factory's chat, with `words`, by every way that writes into a table
    /// 2.2 does not have. A message waits for its answer when the workshop is
    /// killed, so the start after it finds one that was left.
    pub(super) async fn behind_the_program(
        &mut self,
        p: &Programs,
        on: On,
        words: &str,
    ) -> Result<(), String> {
        let back = self.kept.iter().any(|k| !k.lines.rows.is_empty());
        let (served, b) = {
            let since = now();
            let (served, b) = self.opened(p).await?;
            self.all_there(&b, on, since).await?;
            (served, b)
        };
        if on == On::Tree {
            self.same_tables()?;
        }
        if back {
            self.host.said.ok(&format!(
                "the workshop of {} has every line of before, whole, once and in order, the pins, \
                 the presses on the tickets and the answers to senders, each factory its own and \
                 nothing of the other's",
                p.name
            ));
        } else {
            self.host.said.ok(&format!(
                "a person signs in on {}, whose workshop has its sockets handed over and whose \
                 own Interface program has people's address",
                p.name
            ));
        }
        if self.from == On::V2_2 {
            self.host.said.line(
                "     what was said on a ticket is in the store and on no page of this tree, its \
                 presses are: docs/contract.md, \"The chat about a ticket is removed\"",
            );
        }
        self.addresses(&b, on).await?;
        let mut left = Vec::new();
        for k in &mut self.kept {
            let f = k.f;
            if !back {
                k.pin(&b).await?;
            }
            // Twice, as a page sends again what it has no word of.
            let text = format!("{}, a person {words}", f.word);
            let say = json!({"text": text, "key": format!("say {words}")});
            b.press(&f.at("/api/{f}/say"), &say).await?;
            b.press(&f.at("/api/{f}/say"), &say).await?;
            k.said.push(("admin", text.clone()));
            k.replied(&b, &text).await?;

            let text = format!("{}, a sender {words}", f.word);
            let keyed = json!({"key": words.replace(' ', "-"), "message": text});
            let id = k.sent(&b, &keyed).await?;
            let again = k.sent(&b, &keyed).await?;
            if again != id {
                return Err(format!("a message sent twice is {id} and {again}"));
            }
            k.said.push(("sender", text));
            k.wait_answer(&b, id).await?;

            if self.from == On::V2_3 {
                k.hold(&b, on, words).await?;
            }
            k.release(&b, on).await?;
            let log = json!({
                "kind": "log",
                "text": format!("{} {words}", f.pressed),
                "key": format!("log {words}"),
            });
            let row = format!("{LOGIN} added a message to the logbook");
            k.press(&b, on, &log, &row).await?;

            served.holds_back()?;
            let text = format!("{}, a sender {words}: {UNANSWERED}", f.word);
            let id = k.sent(&b, &json!({"text": text})).await?;
            k.said.push(("sender", text));
            left.push(id);
        }
        self.keeps(&b, on).await?;
        let units = served.killed_at(p, UNANSWERED).await?;
        self.down()?;
        for (k, &id) in self.kept.iter_mut().zip(&left) {
            k.left.insert(id);
            let why = "the workshop started again before this message was answered";
            k.answers
                .push((id, json!({"state": "not-answered", "why": why})));
        }

        // With the program that went on.
        let since = now();
        let served = self.host.serve_with(p, &self.asks, units).await?;
        let (served, b) = self.signed_in(p, served).await?;
        for (k, id) in self.kept.iter().zip(left) {
            // Marked once the session starts, which is after the pages answer.
            let what = format!("the mark on message {id} to {}", k.f.name);
            b.until(&what, &k.f.at("/api/{f}/lines?after=0"), |l: &Lines| {
                l.rows
                    .iter()
                    .any(|r| r["seq"] == id && !r["state"].is_null())
            })
            .await?;
        }
        self.all_there(&b, on, since).await?;
        self.keeps(&b, on).await?;
        let units = served.stop(p).await?;
        if self.from == On::V2_3 {
            self.standing = units.map(|units| (units, b.jar));
        }
        self.down()?;
        self.new_rows()?;
        self.host.said.ok(&format!(
            "more is said, sent and pressed in each factory, each once though it is sent twice, \
             and is there after the workshop is killed with a message unanswered: {} have rows of \
             both factories",
            NEW_TABLES.join(", ")
        ));
        Ok(())
    }
}

/// The seconds since 1970, as a line has them.
fn now() -> i64 {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    at.map_or(0, |d| d.as_secs().cast_signed())
}

/// The rows of `factory`'s chat in the store, as its page has them.
fn lines_of(db: &rusqlite::Connection, factory: &str) -> Result<Lines, rusqlite::Error> {
    let mut rows = db.prepare("SELECT seq, line FROM lines WHERE factory = ?1 ORDER BY seq")?;
    let rows = rows.query_map([factory], |r| {
        let (seq, line): (i64, String) = (r.get(0)?, r.get(1)?);
        let line: Value = serde_json::from_str(&line).unwrap_or(Value::String(line));
        Ok(json!({"seq": seq, "line": line}))
    })?;
    Ok(Lines {
        rows: rows.collect::<Result<_, _>>()?,
    })
}

/// How many of [`NEW_TABLES`] the store has.
fn new_tables(db: &rusqlite::Connection) -> Result<usize, rusqlite::Error> {
    let has = |name: &&str| {
        let ask = "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)";
        db.query_row(ask, [name], |r| r.get::<_, bool>(0))
    };
    let mut n = 0;
    for name in &NEW_TABLES {
        n += usize::from(has(name)?);
    }
    Ok(n)
}

/// Each column of each table, with its type, whether it takes no NULL, and its
/// place in the key.
fn columns(db: &rusqlite::Connection) -> Result<BTreeSet<String>, rusqlite::Error> {
    let mut all = db.prepare(
        "SELECT m.name || '.' || c.name || ' ' || c.type || ' ' || c.\"notnull\" || ' ' || c.pk
         FROM sqlite_master AS m, pragma_table_info(m.name) AS c WHERE m.type = 'table'",
    )?;
    all.query_map([], |r| r.get(0))?.collect()
}

/// The store's files of the folder `from` into `to`, in place of those there.
fn store_files(from: &Path, to: &Path) -> Result<(), String> {
    for name in ["chat.db", "chat.db-wal", "chat.db-shm"] {
        let (from, to) = (from.join(name), to.join(name));
        let _ = std::fs::remove_file(&to);
        if from.exists() {
            std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The notes of the hop's settings are the known new lines, in their order,
    /// read here with no release and no network.
    #[test]
    fn the_known_lines_are_the_notes_of_the_settings() {
        let dir = xtask::root().join(FIXTURE);
        let notes = settings::load(&dir).unwrap().notes;
        let said: Vec<String> = notes.iter().map(|n| format!("industry: {n}")).collect();
        assert_eq!(said, NEW_LINES);
    }

    /// Each way in which a chat can lose, double, move or mix its lines is
    /// named, also where the store numbers a line anew.
    #[test]
    fn a_chat_goes_on_only_from_its_own_lines_whole_once_and_in_order() {
        let row = |seq: i64, kind: &str, text: &str| json!({"seq": seq, "line": {"kind": kind, "text": text, "at": 1}});
        let mut k = Kept::of(&FACTORIES[0]);
        let (one, two) = (row(1, "admin", "marmalade"), row(3, "sender", "more"));
        let all = vec![one.clone(), row(2, "millwright", REPLY), two.clone()];
        k.lines.rows.clone_from(&all);
        k.said = vec![
            ("admin", "marmalade".to_owned()),
            ("sender", "more".to_owned()),
        ];
        let with = |more| [all.clone(), vec![more]].concat();
        let on = |rows| k.follows(&Lines { rows });
        let why = |rows| on(rows).unwrap_err();

        assert_eq!(on(all.clone()), Ok(()));
        assert_eq!(on(with(row(4, "note", "a note"))), Ok(()));
        assert!(why([&all[..1], &all[2..]].concat()).contains("lost the line"));
        assert!(why(vec![two, all[1].clone(), one]).contains("does not begin"));
        assert!(why(with(row(4, "admin", "marmalade"))).contains("once each"));
        let other = row(4, "note", FACTORIES[1].word);
        assert!(why(with(other)).contains("the other factory's"));
    }
}
