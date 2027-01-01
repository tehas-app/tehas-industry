//! The commands of a factory's read interface, as a stand-in for the factory: what each
//! prints, how it ends and what it changes. It follows the factory's sources and is held
//! to its programs by the table of scenes ([`crate::read_scenes`]): where it is kinder or
//! harder than they are, `cargo xtask scenes` is red.

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use serde_json::json;

/// A certificate of the factory's, with what a test needs of it beside its pin.
pub trait ReadCert {
    fn make() -> Self;
    /// 64 lower-case hexadecimal digits.
    fn pin(&self) -> &str;
}

/// Failed or refused.
const FAILED: i32 = 1;
const USAGE: i32 = 64;
/// Another command holds the lock.
const BUSY: i32 = 75;
/// A setting that is missing, or no home, or a state that keeps the port shut.
const SETTINGS: i32 = 78;

/// What comes of a start of the read server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadStart {
    Opens,
    /// It ends with this status and opens nothing.
    Ends(i32),
    /// It waits for a clock that can be trusted, and its port is shut.
    Waits,
}

/// The files of a factory's read interface, and what stands round them.
#[derive(Debug)]
pub struct ReadCommands<C> {
    /// The certificate that is served.
    pub served: Option<C>,
    /// Its file is there and does not read.
    pub is_broken: bool,
    /// The certificate that waits.
    pub next: Option<C>,
    /// Its file is there and does not read.
    pub is_next_broken: bool,
    /// The keys of the list, each its id and its name.
    pub keys: Vec<(String, String)>,
    /// The state of the first key of the list, where it is not a good one: `ended`,
    /// `unknown`, or `removed`, which was taken out before and is there again.
    pub first_is: Option<&'static str>,
    /// The keys that the kept log alone has: nobody took them out.
    pub log_only: Vec<(String, String)>,
    /// The kept log has lost what the list needs, so that no key is good.
    pub closed: bool,
    /// The kept log has a key that nobody took out and the list does not hold, by the
    /// factory's word: `list-lost`, where there is no list, or `list-short`.
    pub unlisted: Option<&'static str>,
    /// The list is there and does not read.
    pub is_unreadable: bool,
    /// What the time that was written last says: `good`, `new`, `old`, `ahead`,
    /// `missing`, and `clock` where the system does not trust its clock.
    pub word: &'static str,
    pub written: Option<DateTime<Utc>>,
    /// Another command holds the lock for longer than a command waits.
    pub is_locked: bool,
    /// Nothing can be written.
    pub is_full: bool,
    /// A key was to go on a full disk: its line is in the log, and it opens still.
    pub is_still_open: bool,
    /// The folder cannot be looked into.
    pub is_refused: bool,
    /// The home is not named.
    pub is_homeless: bool,
    /// By which the certificates have their dates: they are the same at each look.
    pub since: DateTime<Utc>,
    /// The end of the certificate that is served, where it is another than `since` gives.
    pub served_ends: Option<DateTime<Utc>>,
    /// The id of the key that was made last.
    pub made: u32,
}

fn text(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// The key with the id `id`, whole.
pub fn read_key(id: &str) -> String {
    format!("tehasr_{id}_{}", "k".repeat(43))
}

impl<C: ReadCert> ReadCommands<C> {
    /// A factory whose read server never ran. The ids of its keys come after `made`.
    pub fn new(made: u32) -> ReadCommands<C> {
        ReadCommands {
            served: None,
            is_broken: false,
            next: None,
            is_next_broken: false,
            keys: Vec::new(),
            first_is: None,
            log_only: Vec::new(),
            closed: false,
            unlisted: None,
            is_unreadable: false,
            word: "new",
            written: None,
            is_locked: false,
            is_full: false,
            is_still_open: false,
            is_refused: false,
            is_homeless: false,
            since: Utc::now(),
            served_ends: None,
            made,
        }
    }

    /// Why the server's look at the keys keeps the port shut. A list that only lacks a
    /// key of the log shuts nothing.
    fn are_keys_bad(&self) -> bool {
        self.closed || self.is_unreadable || self.unlisted == Some("list-lost")
    }

    /// Whether every key is refused for the factory's own files and not for the key.
    pub fn is_without_source(&self) -> bool {
        self.closed || self.is_unreadable
    }

    /// The start of the read server, as far as to its port. The first certificate is made
    /// by it.
    pub fn starts(&mut self) -> ReadStart {
        let is_old = matches!(self.word, "old" | "ahead" | "missing");
        if !self.is_homeless && self.word == "clock" {
            return ReadStart::Waits;
        }
        if self.is_homeless || self.is_refused || is_old || self.are_keys_bad() {
            return ReadStart::Ends(SETTINGS);
        }
        // The lock is waited for before it is looked whether one is to be made.
        if self.is_locked {
            return ReadStart::Ends(FAILED);
        }
        self.settles();
        let is_alone = self.served.is_none();
        // One that waits alone is never taken for the first.
        if self.is_broken || is_alone && (self.is_next_broken || self.next.is_some()) {
            return ReadStart::Ends(SETTINGS);
        }
        // A first certificate has to be written down. The rest of a start does without it.
        if self.is_full {
            return match is_alone {
                true => ReadStart::Ends(FAILED),
                false => ReadStart::Opens,
            };
        }
        if is_alone {
            (self.served, self.served_ends) = (Some(C::make()), None);
        }
        (self.word, self.written) = ("good", Some(Utc::now()));
        ReadStart::Opens
    }

    /// What `tehas <words>` prints, and its exit status. None is no command of the read
    /// interface's.
    pub fn run(&mut self, words: &[&str]) -> Option<(i32, String)> {
        let known = matches!(words.first(), Some(&("read" | "read-cert" | "read-key")));
        if !known {
            return None;
        }
        // The words are read before the home is looked for.
        if self.is_homeless && is_said_right(words) {
            return Some((SETTINGS, String::new()));
        }
        Some(match self.ran(words) {
            Ok(answer) => (0, answer),
            Err(status) => (status, String::new()),
        })
    }

    fn ran(&mut self, words: &[&str]) -> Result<String, i32> {
        // Both forms end alike, and only the one for programs is read here.
        let words = words.strip_suffix(&["--json"]).unwrap_or(words);
        let day = |n| text(Utc::now() + TimeDelta::days(n));
        let cert = |of: &C, ends: DateTime<Utc>| {
            json!({
                "pin": of.pin(), "made": text(ends - TimeDelta::days(90)), "ends": text(ends),
                "certificate": "made up",
            })
        };
        match words {
            ["read-cert", "show"] => {
                if self.is_broken || self.is_refused {
                    return Err(FAILED);
                }
                let usual = self.usual_end();
                let mut shown = json!({"api": 1, "now": day(0), "state": {"word": self.word}});
                if let Some(written) = self.written {
                    shown["state"]["written"] = json!(text(written));
                }
                let ends = self.served_ends.unwrap_or(usual);
                if let Some(of) = &self.served {
                    shown["current"] = cert(of, ends);
                }
                if let Some(of) = &self.next {
                    shown["next"] = cert(of, usual);
                }
                Ok(shown.to_string())
            }
            ["read-cert", "make", how @ ..] => {
                self.can_write()?;
                let is_first = self.served.is_none() && !self.is_broken;
                let is_new = is_first || self.next.is_none() || how.contains(&"--replace");
                if self.is_next_broken || how.contains(&"--replace") {
                    (self.next, self.is_next_broken) = (None, false);
                }
                match is_first {
                    true => (self.served, self.served_ends) = (Some(C::make()), None),
                    false => drop(self.next.get_or_insert_with(C::make)),
                }
                if self.word == "new" {
                    (self.word, self.written) = ("good", Some(Utc::now()));
                }
                let (place, of) = match is_first {
                    true => ("current", &self.served),
                    false => ("next", &self.next),
                };
                let mut answer = cert(of.as_ref().ok_or(FAILED)?, self.usual_end());
                (answer["api"], answer["as"], answer["new"]) =
                    (json!(1), json!(place), json!(is_new));
                Ok(answer.to_string())
            }
            ["read-cert", "switch", "--to", pin] => {
                self.can_write()?;
                let said =
                    |is_done: bool| json!({"api": 1, "switched": is_done, "pin": pin}).to_string();
                if self.served.as_ref().is_some_and(|own| own.pin() == *pin) {
                    return Ok(said(false));
                }
                let next = self.next.take_if(|next| next.pin() == *pin);
                (self.served, self.is_broken) = (Some(next.ok_or(FAILED)?), false);
                self.served_ends = None;
                Ok(said(true))
            }
            ["read-key", "list"] => {
                // One whose removal is in the log opens still where the list cannot be
                // written.
                if self.is_unreadable || self.is_refused || self.is_still_open {
                    return Err(FAILED);
                }
                let rows = self.keys.iter().enumerate().map(|(n, (id, name))| {
                    let state = match (self.closed, self.first_is) {
                        (_, Some(state)) if n == 0 => state,
                        (true, _) => "closed",
                        _ => "good",
                    };
                    json!({"state": state, "id": id, "name": name, "rights": ["status"],
                           "made": day(-1), "ends": day(89)})
                });
                let mut list = json!({"api": 1, "keys": rows.collect::<Vec<_>>()});
                let all = "tehas read-key remove --all";
                match self.unlisted {
                    _ if self.closed => list["closed"] = json!({"word": "log-lost", "step": all}),
                    // While another command is at work nobody knows it for sure.
                    Some(_) if self.is_locked => {}
                    Some("list-short") => {
                        list["unlisted"] = json!({"word": "list-short", "ids": ["0e0e0e0e"],
                            "step": "tehas read-key remove <id>"});
                    }
                    Some(word) => list["unlisted"] = json!({"word": word, "step": all}),
                    None => {}
                }
                self.settles();
                Ok(list.to_string())
            }
            ["read-key", "make", "--name", name, ..] => {
                self.can_write()?;
                if self.closed || self.is_unreadable {
                    return Err(FAILED);
                }
                self.made += 1;
                let id = format!("{:08x}", self.made);
                self.keys.push((id.clone(), (*name).to_owned()));
                // There is a list from here on.
                if self.unlisted == Some("list-lost") {
                    self.unlisted = Some("list-short");
                }
                Ok(
                    json!({"api": 1, "id": id, "name": name, "key": read_key(&id),
                          "rights": ["status"], "sameName": 0, "made": day(0), "ends": day(90)})
                    .to_string(),
                )
            }
            ["read-key", "remove", "--all"] => {
                if self.is_refused {
                    return Err(FAILED);
                }
                let mut gone = std::mem::take(&mut self.keys);
                self.first_is = None;
                // It takes the list away without the lock, and no line of it is written.
                if self.is_locked {
                    (self.closed, self.is_unreadable) = (false, false);
                    self.unlisted = Some("list-lost");
                    self.log_only.append(&mut gone);
                    return Err(BUSY);
                }
                // Those that the list lacks go too, and are named where there is no list
                // that reads.
                let is_lost = self.unlisted == Some("list-lost") || self.is_unreadable;
                let of_the_log = std::mem::take(&mut self.log_only);
                if is_lost {
                    gone.extend(of_the_log);
                }
                let removed = removed(gone, self.is_unreadable);
                (self.closed, self.unlisted, self.is_unreadable) = (false, None, false);
                Ok(removed)
            }
            ["read-key", "remove", id] => {
                if self.is_locked {
                    return Err(BUSY);
                }
                if self.is_unreadable || self.is_refused {
                    return Err(FAILED);
                }
                let is_first = self.keys.first().is_some_and(|(own, _)| own == id);
                if is_first && self.is_full {
                    self.is_still_open = true;
                    return Err(FAILED);
                }
                match is_first {
                    true => self.first_is = None,
                    false => self.settles(),
                }
                let all = self.keys.drain(..).partition(|(own, _)| own == id);
                let (mut gone, stays): (Vec<_>, _) = all;
                self.keys = stays;
                let logged = self.log_only.iter().position(|(own, _)| own == id);
                if let Some(n) = logged {
                    gone.push(self.log_only.remove(n));
                    // The list is there from here on.
                    self.unlisted = match self.log_only.is_empty() {
                        true => None,
                        false => Some("list-short"),
                    };
                }
                Ok(removed(gone, false))
            }
            ["read", "confirm"] => {
                if self.word == "clock" {
                    return Err(FAILED);
                }
                if self.is_refused {
                    return Err(FAILED);
                }
                if self.word == "new" {
                    return Ok("nothing to confirm".to_owned());
                }
                let is_back = self.first_is == Some("removed");
                if self.are_keys_bad() || self.unlisted.is_some() || is_back {
                    return Err(FAILED);
                }
                self.can_write()?;
                let is_alone = self.served.is_none();
                let waits = self.next.is_some() && (is_alone || self.keys.is_empty());
                if self.is_broken || waits || is_alone && self.is_next_broken {
                    return Err(FAILED);
                }
                (self.word, self.written) = ("good", Some(Utc::now()));
                Ok("confirmed".to_owned())
            }
            _ => Err(USAGE),
        }
    }

    /// When a certificate ends that nothing is said of.
    fn usual_end(&self) -> DateTime<Utc> {
        self.since + TimeDelta::days(80)
    }

    /// A key that was taken out before goes from the list with the first look at it.
    fn settles(&mut self) {
        if self.first_is == Some("removed") && !self.is_locked && !self.is_full {
            self.keys.remove(0);
            self.first_is = None;
        }
    }

    fn can_write(&self) -> Result<(), i32> {
        match (self.is_locked, self.is_full || self.is_refused) {
            (true, _) => Err(BUSY),
            (_, true) => Err(FAILED),
            _ => Ok(()),
        }
    }
}

/// Whether `words` are those of a command, with no word that it does not know.
fn is_said_right(words: &[&str]) -> bool {
    let words = words.strip_suffix(&["--json"]).unwrap_or(words);
    matches!(
        words,
        ["read-cert", "show" | "make", ..]
            | ["read-cert", "switch", "--to", _]
            | ["read-key", "list"]
            | ["read-key", "make", "--name", _, ..]
            | ["read-key", "remove", _]
            | ["read", "confirm"]
    )
}

/// The answer of a removal, whose list did not read where `is_unreadable`.
fn removed(gone: Vec<(String, String)>, is_unreadable: bool) -> String {
    let gone = gone
        .iter()
        .map(|(id, name)| json!({"id": id, "name": name}));
    let mut answer = json!({"api": 1, "removed": gone.collect::<Vec<_>>()});
    if is_unreadable {
        answer["unreadable"] = json!(true);
    }
    answer.to_string()
}
