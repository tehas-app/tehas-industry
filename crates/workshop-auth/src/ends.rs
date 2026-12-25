//! The sign-ins that ended lately, for a refusal of the code host that comes
//! after the end of the one it was asked for. The sign-ins of the web
//! ([`crate::Auth`]) and those of the Interface's program each have one, and
//! go by it in the same way.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use crate::auth::{Person, SIGN_INS};

/// How long the end of a sign-in is kept for a refusal that comes after it, in
/// seconds: longer than any question takes.
const ENDED_TTL: i64 = 600;
/// The most of them kept; past it the oldest go.
const ENDED_MAX: usize = 1024;

/// A sign-in that ended, by whatever ended it.
struct Ended {
    at: i64,
    /// The count of the sign-ins at its end: a question that began before it
    /// has seen less.
    nth: u64,
    /// The questions that were lent no token since, and are not answered yet.
    unlent: u32,
}

/// The sign-ins that ended lately, by their key.
#[derive(Default)]
pub struct Ends(HashMap<String, Ended>);

impl Ends {
    /// Keeps that the sign-ins of `keys` are over at `now`.
    pub fn note(&mut self, keys: impl IntoIterator<Item = String>, now: i64) {
        self.0.retain(|_, e| now - e.at <= ENDED_TTL);
        let mut keys = keys.into_iter().peekable();
        if keys.peek().is_none() {
            return;
        }
        let nth = SIGN_INS.fetch_add(1, Ordering::SeqCst) + 1;
        for key in keys {
            let (at, unlent) = (now, 0);
            self.0.insert(key, Ended { at, nth, unlent });
        }
        while self.0.len() > ENDED_MAX {
            let oldest = self.0.iter().min_by_key(|(_, e)| e.nth);
            let Some(oldest) = oldest.map(|(k, _)| k.clone()) else {
                break;
            };
            self.0.remove(&oldest);
        }
    }

    /// A question was lent no token of the sign-in with `key`, which is over:
    /// its answer refuses nothing.
    pub fn lent_nothing(&mut self, key: &str) {
        if let Some(e) = self.0.get_mut(key) {
            e.unlent += 1;
        }
    }

    /// Whether the token of `person`, whose sign-in is over, was refused by an
    /// answer to a question from before its end. Of two answers one of which
    /// was lent no token, the first counts as that one.
    pub fn refused_since(&mut self, person: &Person, now: i64) -> bool {
        let Some(e) = self.0.get_mut(person.key()) else {
            return false;
        };
        if e.unlent > 0 {
            e.unlent -= 1;
            return false;
        }
        now - e.at <= ENDED_TTL && person.seen() < e.nth
    }
}
