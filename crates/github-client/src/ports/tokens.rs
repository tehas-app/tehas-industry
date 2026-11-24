//! `Tokens`: the adapter's `TokenStore` in memory, what `Client` keeps in
//! its token and installation maps today, keyed the ports' way. A token is
//! kept by what it covers and its scope, so one project's token, or one
//! set's, never overwrites another's. The installation of a project is its
//! `Kept::Grant` fact and the App's login its `Kept::Me`, so a mint looks
//! neither up twice. A program that shares tokens across processes gives
//! the site a store of its own instead.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use tehas_ports::{Covers, Kept, Scope, SiteId, Token, TokenLock, TokenStore};

/// The keys being minted, and the wait for one to be done.
type Mints = Arc<(Mutex<HashSet<(Covers, Scope)>>, Condvar)>;

/// The factory's tokens and facts, in this process.
#[derive(Default)]
pub(crate) struct Tokens {
    inner: Mutex<Held>,
    minting: Mints,
}

#[derive(Default)]
struct Held {
    tokens: HashMap<(Covers, Scope), Token>,
    facts: HashMap<(SiteId, Kept), String>,
    /// What it was asked to keep, oldest first, for the laws to read.
    #[cfg(test)]
    asked: Vec<(Covers, Scope)>,
}

impl Tokens {
    pub(crate) fn new() -> Tokens {
        Tokens::default()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl TokenStore for Tokens {
    fn kept(&self, covers: &Covers, scope: Scope, left: u32) -> Option<Token> {
        let least = net::now().saturating_add(i64::from(left));
        lock(&self.inner)
            .tokens
            .get(&(covers.clone(), scope))
            .filter(|t| t.until.secs() >= least)
            .cloned()
    }

    fn keep(&self, covers: &Covers, scope: Scope, token: &Token) -> bool {
        let mut held = lock(&self.inner);
        #[cfg(test)]
        held.asked.push((covers.clone(), scope));
        held.tokens.insert((covers.clone(), scope), token.clone());
        true
    }

    fn forget(&self, covers: &Covers, scope: Option<Scope>) -> bool {
        let mut held = lock(&self.inner);
        held.tokens
            .retain(|(c, s), _| !(c == covers && scope.is_none_or(|x| x == *s)));
        if scope.is_none()
            && let Covers::Site(site) = covers
        {
            held.facts.retain(|(s, _), _| s != site);
        }
        true
    }

    fn fact(&self, site: &SiteId, what: Kept) -> Option<String> {
        lock(&self.inner).facts.get(&(site.clone(), what)).cloned()
    }

    fn keep_fact(&self, site: &SiteId, what: Kept, value: &str) -> bool {
        lock(&self.inner)
            .facts
            .insert((site.clone(), what), value.to_owned());
        true
    }

    /// One mint of a key at a time in this process: a second waits for the
    /// first, then finds its token kept.
    fn lock(&self, covers: &Covers, scope: Scope, wait: u32) -> Option<TokenLock> {
        let key = (covers.clone(), scope);
        let until = Instant::now() + Duration::from_secs(u64::from(wait));
        let (held, freed) = &*self.minting;
        let mut minting = lock(held);
        while minting.contains(&key) {
            let left = until.checked_duration_since(Instant::now())?;
            minting = freed
                .wait_timeout(minting, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        minting.insert(key.clone());
        Some(TokenLock(Box::new(Minting {
            key,
            minting: Arc::clone(&self.minting),
        })))
    }
}

/// A mint held: dropped, the next waiting one goes.
struct Minting {
    key: (Covers, Scope),
    minting: Mints,
}

impl Drop for Minting {
    fn drop(&mut self) {
        let (held, freed) = &*self.minting;
        lock(held).remove(&self.key);
        freed.notify_all();
    }
}

#[cfg(test)]
impl tehas_ports::laws::TokenLog for Tokens {
    fn kept(&self) -> Vec<(Covers, Scope)> {
        lock(&self.inner).asked.clone()
    }
}
