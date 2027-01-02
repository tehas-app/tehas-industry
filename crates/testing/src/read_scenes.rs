//! The table of scenes: each command of a factory's read interface in each state that a
//! factory can be in, how it ends, what it answers and what it leaves. The stand-in
//! ([`ReadCommands`]) plays it in the tests, and the factory's own programs play it in
//! `cargo xtask scenes`. Both are held to the one table, so the stand-in is neither kinder
//! nor harder than the factory of the commit that the table names.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use chrono::TimeDelta;
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::{ReadCert, ReadCommands, ReadStart, check};

/// The commands, by which a line of the table begins.
pub const READ_COMMANDS: [&str; 11] = [
    "read-cert show",
    "read-key list",
    "read-key remove ID",
    "read-key remove NONE",
    "read-key remove --all",
    "read confirm",
    "start",
    "read-cert make",
    "read-cert switch",
    "read-key make",
    "a bad argument",
];

/// The states. In each but `new` the factory has a certificate, two keys and the time of
/// now, and then what the name says happened.
pub const READ_STATES: [&str; 37] = [
    "ready",
    "new",
    "list-lost",
    "log-lost",
    "both-lost",
    "list-short",
    "list-broken",
    "log-broken",
    // The log was lost, and a command has seen it.
    "closed",
    "no-keys",
    // The first of the two keys has ended, has what the release does not know, or was
    // taken out and stands in an older list that was put back.
    "key-ended",
    "key-unknown",
    "key-back",
    "cert-none",
    "cert-broken",
    // The one that is served ends in three days, or ended yesterday.
    "cert-old",
    "cert-ended",
    "cert-waits",
    "cert-waits-alone",
    "cert-waits-no-key",
    "next-broken-alone",
    "old",
    "ahead",
    "missing",
    // The time is there and does not read.
    "time-broken",
    "clock",
    "full",
    "locked",
    // The folder is without rights.
    "refused",
    "no-home",
    // The switch of the read server is not set.
    "no-setting",
    "silent",
    "list-lost+old",
    "closed+old",
    "list-short+old",
    "list-broken+old",
    "cert-waits-alone+old",
];

/// What came of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadSeenScene {
    /// The exit status, `waits` for a command that does not end, or `silent`.
    pub exit: String,
    /// What its answer says, in the words of [`read_signs`]; `-` is no answer.
    pub answer: String,
    /// What `read-cert show` and `read-key list` say after it, where it can change them.
    pub then: String,
}

/// One line of the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadScene {
    pub command: String,
    /// One of [`READ_STATES`], or `*` for each that has no line of its own.
    pub state: String,
    pub seen: ReadSeenScene,
    /// Why the factory's programs do not play it, and who looked. None: they do.
    pub left_out: Option<String>,
    /// Whether the stand-in does not have it yet either.
    pub is_later: bool,
}

/// The kit of the factory's release that industry carries.
fn kit() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vendor/tehas")
}

/// The folder of the factory's schemas.
fn schemas_folder() -> PathBuf {
    kit().join("api")
}

/// The commit of the factory that the table and the schemas are of: the kit's.
pub fn read_commit() -> String {
    let manifest = std::fs::read_to_string(kit().join("MANIFEST")).unwrap();
    let commit = manifest.lines().find_map(|l| l.strip_prefix("commit "));
    commit.expect("the kit names its commit").to_owned()
}

/// The table as it stands.
pub fn read_scenes() -> String {
    let file = "fixtures/read-scenes/scenes.tsv";
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(file);
    std::fs::read_to_string(file).unwrap()
}

/// The commit of the factory whose programs played `table` last, by its own word.
pub fn read_played(table: &str) -> Option<&str> {
    let by = |l: &'_ str| l.starts_with("# played by ");
    let line = table.lines().find(|l| by(l))?;
    Some(line.split_once('@')?.1)
}

/// The lines of `table`.
pub fn read_table(table: &str) -> Result<Vec<ReadScene>, String> {
    let lines = table
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let line = |line: &str| {
        let parts: Vec<&str> = line.split('\t').collect();
        let [command, state, exit, answer, then, real] = parts[..] else {
            return Err(format!("not six parts: {line}"));
        };
        let left_out = match real.split_once(": ") {
            None if real == "yes" => None,
            Some(("no" | "later", why)) if why.len() > 20 => Some(why.to_owned()),
            _ => return Err(format!("no word on the factory's programs: {line}")),
        };
        Ok(ReadScene {
            command: command.to_owned(),
            state: state.to_owned(),
            seen: ReadSeenScene {
                exit: exit.to_owned(),
                answer: answer.to_owned(),
                then: then.to_owned(),
            },
            left_out,
            is_later: real.starts_with("later: "),
        })
    };
    lines.map(line).collect()
}

/// The line of `command` in `state`.
pub fn read_scene<'t>(table: &'t [ReadScene], command: &str, state: &str) -> Option<&'t ReadScene> {
    let of = |want: &str| {
        let mut lines = table.iter().filter(|s| s.command == command);
        lines.find(|s| s.state == want)
    };
    of(state).or_else(|| of("*"))
}

/// What a schema says of an answer, as far as its words go.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Schema {
    properties: BTreeMap<String, Schema>,
    items: Option<Box<Schema>>,
    #[serde(rename = "enum")]
    words: Vec<String>,
}

impl Schema {
    fn of(name: &str) -> Schema {
        let file = schemas_folder().join(format!("{name}.schema.json"));
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
    }

    fn at(&self, name: &str) -> &Schema {
        &self.properties[name]
    }
}

/// Each word of the schemas, and how an answer that has it reads in the table.
fn words() -> Vec<(String, String)> {
    let (show, list) = (Schema::of("read-cert-show"), Schema::of("read-key-list"));
    let key = list.at("keys").items.as_ref().unwrap();
    let mut all = Vec::new();
    let mut of = |schema: &Schema, sign: &dyn Fn(&str) -> String| {
        assert!(!schema.words.is_empty(), "the words moved in the schemas");
        let words = schema.words.iter();
        all.extend(words.map(|word| (word.clone(), sign(word))));
    };
    of(show.at("state").at("word"), &|w| format!("word={w}"));
    for field in ["closed", "unlisted"] {
        of(list.at(field).at("word"), &|w| format!("{field}={w}"));
    }
    of(key.at("state"), &|w| format!("{w}*"));
    all
}

/// The exit statuses that the factory's contract gives these commands: a part of its
/// host/docs/contract.md at [`read_commit`], byte for byte, which the kit does not bring.
fn statuses() -> Vec<String> {
    let file =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/read-scenes/exit-statuses.md");
    let text = std::fs::read_to_string(file).unwrap();
    let rows = text
        .lines()
        .filter_map(|l| l.strip_prefix("| ")?.split_once(" |"));
    let numbers = rows.map(|(first, _)| first.to_owned());
    numbers.filter(|n| n.parse::<u8>().is_ok()).collect()
}

/// What `table` lacks or says twice: a command or a schema of one, a state, a word of
/// the schemas, or a status of the contract without a line.
pub fn read_table_lacks(table: &[ReadScene]) -> Vec<String> {
    let mut lacks = Vec::new();
    let mut seen = BTreeSet::new();
    for scene in table {
        let (command, state) = (scene.command.as_str(), scene.state.as_str());
        if !seen.insert((command, state)) {
            lacks.push(format!("{command}, {state}: twice"));
        }
        if !READ_COMMANDS.contains(&command) || state != "*" && !READ_STATES.contains(&state) {
            lacks.push(format!("{command}, {state}: no such command or state"));
        }
        // Each other state can be made for the programs, and is.
        if scene.left_out.is_some() && !scene.is_later && state != "silent" {
            lacks.push(format!(
                "{command}, {state}: left out, and the programs can play it"
            ));
        }
    }
    for command in READ_COMMANDS {
        for state in READ_STATES {
            if read_scene(table, command, state).is_none() {
                lacks.push(format!("{command}, {state}: no line"));
            }
        }
    }
    // A command whose answer has a schema.
    for entry in std::fs::read_dir(schemas_folder()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let of = name.strip_suffix(".schema.json").and_then(|n| {
            let of = ["read-cert", "read-key"]
                .iter()
                .find(|of| n.starts_with(**of))?;
            Some(format!("{of} {}", &n[of.len() + 1..]))
        });
        if let Some(of) = of
            && !READ_COMMANDS.iter().any(|c| c.starts_with(&of))
        {
            lacks.push(format!("{of}: a command of the schemas without a line"));
        }
    }
    let answers = |sign: &str| {
        let has = |text: &str| text.split(' ').any(|part| part.starts_with(sign));
        table
            .iter()
            .any(|s| has(&s.seen.answer) || has(&s.seen.then))
    };
    for (word, sign) in words() {
        if !answers(&sign) {
            lacks.push(format!("{word}: a word of the schemas without a line"));
        }
    }
    for status in statuses() {
        if !table.iter().any(|s| s.seen.exit == status) {
            lacks.push(format!(
                "{status}: an exit status of the contract without a line"
            ));
        }
    }
    lacks
}

/// `read-cert show`, as far as the table goes.
#[derive(Deserialize)]
struct Show {
    state: State,
    current: Option<Current>,
    next: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct Current {
    ends: chrono::DateTime<chrono::Utc>,
}

#[derive(Deserialize)]
struct State {
    word: String,
    written: Option<IgnoredAny>,
}

/// `read-key list`.
#[derive(Deserialize)]
struct List {
    keys: Vec<Key>,
    closed: Option<Sign>,
    unlisted: Option<Sign>,
}

#[derive(Deserialize)]
struct Key {
    state: String,
}

#[derive(Deserialize)]
struct Sign {
    word: String,
}

/// `read-key remove`.
#[derive(Deserialize)]
struct Taken {
    removed: Vec<IgnoredAny>,
    unreadable: Option<IgnoredAny>,
}

fn signs_of(command: &str, printed: &str) -> Result<Vec<String>, serde_json::Error> {
    let mut signs = Vec::new();
    let mut has = |is_there: bool, name: &str| signs.extend(is_there.then(|| name.to_owned()));
    match command {
        "read-cert show" => {
            let show: Show = serde_json::from_str(printed)?;
            has(true, &format!("word={}", show.state.word));
            has(show.state.written.is_some(), "written");
            let left = show.current.map(|c| c.ends - chrono::Utc::now());
            has(left.is_some(), "current");
            has(left.is_some_and(|left| left <= TimeDelta::zero()), "ended");
            has(
                left.is_some_and(|l| l > TimeDelta::zero() && l < TimeDelta::days(7)),
                "ends-soon",
            );
            has(show.next.is_some(), "next");
        }
        "read-key list" => {
            let list: List = serde_json::from_str(printed)?;
            let mut counts = BTreeMap::new();
            for key in list.keys {
                *counts.entry(key.state).or_insert(0) += 1;
            }
            for (state, n) in &counts {
                has(true, &format!("{state}*{n}"));
            }
            has(counts.is_empty(), "no-key");
            for (field, sign) in [("closed", list.closed), ("unlisted", list.unlisted)] {
                if let Some(sign) = sign {
                    has(true, &format!("{field}={}", sign.word));
                }
            }
        }
        _ => {
            let taken: Taken = serde_json::from_str(printed)?;
            has(true, &format!("took*{}", taken.removed.len()));
            has(taken.unreadable.is_some(), "unreadable");
        }
    }
    Ok(signs)
}

/// What the answer `printed` of `command` says, in a few words that hold for every run:
/// no id, no pin and no time.
pub fn read_signs(command: &str, printed: &str) -> String {
    match signs_of(command, printed) {
        Ok(signs) => signs.join(" "),
        Err(e) => format!("no-answer-of-it: {e}"),
    }
}

/// Where the answer `printed` of `command` does not fit the factory's schema of it. A
/// command that failed prints none.
pub fn read_unfit(command: &str, printed: &str) -> Vec<String> {
    // `read confirm` speaks to a person alone.
    if printed.is_empty() || command == "read confirm" {
        return Vec::new();
    }
    let name = command.split(' ').take(2).collect::<Vec<_>>().join("-");
    let file = schemas_folder().join(format!("{name}.schema.json"));
    let schema = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    match serde_json::from_str(printed) {
        Ok(answer) => check(&schema, &answer),
        Err(e) => vec![e.to_string()],
    }
}

/// What the two looks after a command say, as one part of a line.
pub fn read_then(show: (&str, &str), list: (&str, &str)) -> String {
    let of = |command: &str, (exit, printed): (&str, &str)| match exit {
        "0" => read_signs(command, printed),
        exit => format!("ends-{exit}"),
    };
    format!(
        "{} / {}",
        of("read-cert show", show),
        of("read-key list", list)
    )
}

/// Whether `command` can change what the looks say.
pub fn read_changes(command: &str) -> bool {
    !["read-cert show", "read-key list", "a bad argument"].contains(&command)
}

/// The key of a scene that `read-key remove ID` takes out.
const KEYS: [&str; 2] = ["0a0a0a0a", "0b0b0b0b"];

struct Plain(String);

impl ReadCert for Plain {
    fn make() -> Plain {
        Plain("0a".repeat(32))
    }

    fn pin(&self) -> &str {
        &self.0
    }
}

/// The stand-in in `state`.
fn stands(state: &str) -> ReadCommands<Plain> {
    let mut f = ReadCommands::new(0);
    let key = |id: &str| (id.to_owned(), "industry-watch".to_owned());
    f.served = Some(Plain::make());
    f.keys = KEYS.map(key).to_vec();
    (f.word, f.written) = ("good", Some(chrono::Utc::now()));
    f.comes_to(state);
    f
}

impl<C: ReadCert> ReadCommands<C> {
    /// What the name of `state`, one of [`READ_STATES`], says happens to a factory that has
    /// a certificate and keys. That the switch is not set or that nothing answers is not of
    /// its files, and changes nothing here.
    pub fn comes_to(&mut self, state: &str) {
        for part in state.split('+') {
            self.comes_to_one(part);
        }
    }

    fn comes_to_one(&mut self, part: &str) {
        match part {
            "ready" | "no-setting" | "silent" => {}
            "new" => *self = ReadCommands::new(self.made),
            "list-lost" => {
                self.log_only = std::mem::take(&mut self.keys);
                self.unlisted = Some("list-lost");
            }
            "log-lost" | "log-broken" | "closed" => self.closed = true,
            "both-lost" | "no-keys" => self.keys.clear(),
            "list-short" => {
                self.log_only = self.keys.split_off(1);
                self.unlisted = Some("list-short");
            }
            "list-broken" => {
                self.log_only = std::mem::take(&mut self.keys);
                self.is_unreadable = true;
            }
            "key-ended" => self.first_is = Some("ended"),
            "key-unknown" => self.first_is = Some("unknown"),
            "key-back" => self.first_is = Some("removed"),
            "cert-none" => self.served = None,
            "cert-broken" => self.is_broken = true,
            "cert-old" => self.served_ends = Some(chrono::Utc::now() + TimeDelta::days(3)),
            "cert-ended" => self.served_ends = Some(chrono::Utc::now() - TimeDelta::days(1)),
            "cert-waits" => self.next = Some(C::make()),
            "cert-waits-alone" => self.next = self.served.take(),
            "cert-waits-no-key" => {
                self.keys.clear();
                self.next = Some(C::make());
            }
            "next-broken-alone" => (self.served, self.is_next_broken) = (None, true),
            "old" => self.word = "old",
            "ahead" => self.word = "ahead",
            "missing" | "time-broken" => (self.word, self.written) = ("missing", None),
            "clock" => self.word = "clock",
            "full" => self.is_full = true,
            "locked" => self.is_locked = true,
            "refused" => self.is_refused = true,
            "no-home" => self.is_homeless = true,
            other => panic!("no such state: {other}"),
        }
    }
}

/// What the stand-in makes of `command` in `state`, and where an answer of it does not
/// fit the factory's schemas.
pub fn read_stand_in(command: &str, state: &str) -> (ReadSeenScene, Vec<String>) {
    let silent = ReadSeenScene {
        exit: "silent".to_owned(),
        answer: "-".to_owned(),
        then: "-".to_owned(),
    };
    if state == "silent" {
        return (silent, Vec::new());
    }
    let mut f = stands(state);
    let (exit, printed) = match command {
        "start" if state == "no-setting" => ("0".to_owned(), String::new()),
        "start" => match f.starts() {
            ReadStart::Opens => ("opens".to_owned(), String::new()),
            ReadStart::Ends(status) => (status.to_string(), String::new()),
            ReadStart::Waits => ("waits".to_owned(), String::new()),
        },
        command => {
            let line = match command {
                "a bad argument" => "read-key list --odd",
                command => command,
            };
            let line = line.replace("ID", KEYS[0]).replace("NONE", "0dd0dd00");
            let mut words: Vec<&str> = line.split(' ').collect();
            if command.starts_with("read-") {
                words.push("--json");
            }
            let (status, printed) = f.run(&words).unwrap();
            (status.to_string(), printed)
        }
    };
    let mut unfit = read_unfit(command, &printed);
    let then = match read_changes(command) {
        false => "-".to_owned(),
        true => {
            // Whoever looks after it has a home, and nobody holds the lock any more.
            (f.is_homeless, f.is_locked) = (false, false);
            let mut look = |line: &str| {
                let mut words: Vec<&str> = line.split(' ').collect();
                words.push("--json");
                let (status, printed) = f.run(&words).unwrap();
                unfit.extend(read_unfit(line, &printed));
                (status.to_string(), printed)
            };
            let (show, list) = (look("read-cert show"), look("read-key list"));
            read_then((&show.0, &show.1), (&list.0, &list.1))
        }
    };
    let answer = match exit.as_str() {
        "0" if command.starts_with("read-") => read_signs(command, &printed),
        _ => "-".to_owned(),
    };
    (ReadSeenScene { exit, answer, then }, unfit)
}
