//! The sessions, kept in memory. The proxy restarting signs everyone out,
//! which costs a redirect to GitHub and back.
//!
//! A visitor signs in to GitHub once, at `login.<domain>`, which keeps its
//! own session there. Every other name gets a session of its own through a
//! redirect to `login.<domain>` and back with a one-time code. A name's
//! session lasts only as long as the sign-in it came from, so signing out
//! at `login.<domain>` signs out of every name.
//!
//! Nothing here reads the clock or makes an id: both come in.

use std::collections::HashMap;

/// How long a sign-in lasts, in seconds.
pub const LOGIN_LIFE: i64 = 12 * 3600;
/// How long a one-time code may wait to be used.
pub const CODE_LIFE: i64 = 60;
/// How long a visitor may take at GitHub.
pub const STATE_LIFE: i64 = 600;
/// The most entries of one kind; past it, new ones are refused.
const KEPT_MAX: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    /// The visitor's GitHub login.
    pub login: String,
    /// The token the sign-out form carries.
    pub csrf: String,
    pub expires: i64,
}

struct Name {
    host: String,
    login: String,
}

struct Code {
    host: String,
    login: String,
    expires: i64,
}

struct State {
    to: String,
    expires: i64,
}

#[derive(Default)]
pub struct Sessions {
    logins: HashMap<String, Login>,
    names: HashMap<String, Name>,
    codes: HashMap<String, Code>,
    states: HashMap<String, State>,
}

impl Sessions {
    fn prune(&mut self, now: i64) {
        self.logins.retain(|_, l| now < l.expires);
        let logins = &self.logins;
        self.names.retain(|_, n| logins.contains_key(&n.login));
        self.codes.retain(|_, c| now < c.expires);
        self.states.retain(|_, s| now < s.expires);
    }

    fn room(&mut self, len: impl Fn(&Self) -> usize, now: i64) -> bool {
        if len(self) >= KEPT_MAX {
            self.prune(now);
        }
        len(self) < KEPT_MAX
    }

    /// A sign-in at `login.<domain>`. False when there is no room.
    pub fn open_login(&mut self, id: &str, login: &str, csrf: &str, now: i64) -> bool {
        if !self.room(|s| s.logins.len(), now) {
            return false;
        }
        self.logins.insert(
            id.to_owned(),
            Login {
                login: login.to_owned(),
                csrf: csrf.to_owned(),
                expires: now + LOGIN_LIFE,
            },
        );
        true
    }

    pub fn login(&self, id: &str, now: i64) -> Option<&Login> {
        self.logins.get(id).filter(|l| now < l.expires)
    }

    /// Sign out: the sign-in and every name's session that came from it.
    pub fn close_login(&mut self, id: &str) {
        self.logins.remove(id);
        self.names.retain(|_, n| n.login != id);
        self.codes.retain(|_, c| c.login != id);
    }

    /// Where a visitor goes after GitHub, by the OAuth state they carry.
    pub fn add_state(&mut self, state: &str, to: &str, now: i64) -> bool {
        if !self.room(|s| s.states.len(), now) {
            return false;
        }
        self.states.insert(
            state.to_owned(),
            State {
                to: to.to_owned(),
                expires: now + STATE_LIFE,
            },
        );
        true
    }

    /// The target of a state, once.
    pub fn take_state(&mut self, state: &str, now: i64) -> Option<String> {
        self.states
            .remove(state)
            .filter(|s| now < s.expires)
            .map(|s| s.to)
    }

    /// A one-time code that opens a session at `host` for sign-in `login`.
    pub fn add_code(&mut self, code: &str, host: &str, login: &str, now: i64) -> bool {
        if self.login(login, now).is_none() || !self.room(|s| s.codes.len(), now) {
            return false;
        }
        self.codes.insert(
            code.to_owned(),
            Code {
                host: host.to_owned(),
                login: login.to_owned(),
                expires: now + CODE_LIFE,
            },
        );
        true
    }

    /// Use a code at `host`: a session `id` there, and how many seconds it
    /// has left. A code is good once, at the name it was made for.
    pub fn redeem(&mut self, code: &str, host: &str, id: &str, now: i64) -> Option<i64> {
        let c = self.codes.remove(code)?;
        if c.host != host || now >= c.expires {
            return None;
        }
        let left = self.login(&c.login, now)?.expires - now;
        if !self.room(|s| s.names.len(), now) {
            return None;
        }
        self.names.insert(
            id.to_owned(),
            Name {
                host: host.to_owned(),
                login: c.login,
            },
        );
        Some(left)
    }

    /// The GitHub login behind session `id` at `host`, while its sign-in lasts.
    pub fn name(&self, id: &str, host: &str, now: i64) -> Option<&str> {
        let n = self.names.get(id).filter(|n| n.host == host)?;
        self.login(&n.login, now).map(|l| l.login.as_str())
    }
}
