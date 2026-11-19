//! Reads kept for a short time, so the readers of one process do not ask
//! GitHub the same question twice within it. [`crate::Client`] keeps them,
//! keyed by repository, the question's name and a part (its variables, or
//! which part of an answer).
//!
//! A kept read is served only while it is younger than the age its caller
//! names, and only while this process has written nothing to its repository
//! since the read began: a person never sees their own change missing. Each
//! write the client makes to a repository (a REST request that is not a
//! `GET`, a GraphQL mutation) moves that repository's generation on, once
//! before the request goes and once more when its answer is back, and a read
//! kept under an older generation is never served again: a read that began
//! while a write was out is not served after it.
//!
//! [`usable`], [`repo_of`] and [`taggable`] are pure.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

/// How many reads are kept at most. Past it the oldest go.
const KEPT_MAX: usize = 256;
/// How many REST answers are kept for their ETags at most.
pub const TAGGED_MAX: usize = 256;

/// Whether a read kept `age` ago under the repository's generation `kept`
/// may be served to a caller that takes reads up to `max_age` old, while the
/// repository's generation is `now`. Pure.
pub fn usable(age: Duration, max_age: Duration, kept: u64, now: u64) -> bool {
    kept == now && age < max_age
}

/// Whether a REST `GET` of `url` is worth asking again with an ETag: not
/// one whose `since` moves on each time it is asked, which never matches
/// the last answer's. Pure.
pub fn taggable(url: &str) -> bool {
    let query = url.split_once('?').map_or("", |(_, q)| q);
    !query.split('&').any(|kv| kv.starts_with("since="))
}

/// The repository (`owner/name`, in lower case) a REST path under the API
/// root names, if any: `/repos/{owner}/{name}/...`. Pure.
pub fn repo_of(path: &str) -> Option<String> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    if parts.next()? != "repos" {
        return None;
    }
    let owner = parts.next()?;
    let name = parts.next()?;
    Some(format!("{owner}/{name}").to_ascii_lowercase())
}

/// A read as it was kept.
#[derive(Clone, Debug)]
pub struct Kept {
    pub value: Arc<Value>,
    /// When the read began.
    pub at: Instant,
}

#[derive(Debug)]
struct Entry {
    kept: Kept,
    generation: u64,
}

type Key = (String, String, String);

/// What one client keeps.
#[derive(Debug, Default)]
pub struct Cache {
    generations: Mutex<BTreeMap<String, u64>>,
    kept: Mutex<BTreeMap<Key, Entry>>,
    /// The last answer to each REST `GET`, by URL and token's owner, with
    /// its ETag.
    tagged: Mutex<Tagged>,
}

/// The REST answers kept with their ETags, each with when it was kept, so
/// the oldest goes first.
#[derive(Debug, Default)]
struct Tagged {
    by: BTreeMap<String, (String, bytes::Bytes, u64)>,
    next: u64,
}

fn lower(repo: &str) -> String {
    repo.to_ascii_lowercase()
}

impl Cache {
    /// `repo`'s generation: how many writes this process has made to it.
    pub fn generation(&self, repo: &str) -> u64 {
        let g = self.generations.lock().unwrap_or_else(|e| e.into_inner());
        g.get(&lower(repo)).copied().unwrap_or(0)
    }

    /// A write to `repo`: nothing read of it before is served again.
    pub fn wrote(&self, repo: &str) {
        let mut g = self.generations.lock().unwrap_or_else(|e| e.into_inner());
        *g.entry(lower(repo)).or_insert(0) += 1;
    }

    /// The read of `name` and `part` on `repo`, when it is [`usable`] for a
    /// caller that takes reads up to `max_age` old.
    pub fn get(&self, repo: &str, name: &str, part: &str, max_age: Duration) -> Option<Kept> {
        let now = self.generation(repo);
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let e = kept.get(&(lower(repo), name.to_owned(), part.to_owned()))?;
        usable(e.kept.at.elapsed(), max_age, e.generation, now).then(|| e.kept.clone())
    }

    /// Keeps `value`, read of `name` and `part` on `repo` from `at`, when
    /// the repository's generation was `generation`.
    pub fn put(
        &self,
        repo: &str,
        name: &str,
        part: &str,
        generation: u64,
        at: Instant,
        value: Value,
    ) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() >= KEPT_MAX
            && let Some(oldest) = kept
                .iter()
                .min_by_key(|(_, e)| e.kept.at)
                .map(|(k, _)| k.clone())
        {
            kept.remove(&oldest);
        }
        kept.insert(
            (lower(repo), name.to_owned(), part.to_owned()),
            Entry {
                kept: Kept {
                    value: Arc::new(value),
                    at,
                },
                generation,
            },
        );
    }

    /// The ETag and the body last answered to `key`, a REST `GET`.
    pub fn tag(&self, key: &str) -> Option<(String, bytes::Bytes)> {
        let t = self.tagged.lock().unwrap_or_else(|e| e.into_inner());
        t.by.get(key)
            .map(|(tag, body, _)| (tag.clone(), body.clone()))
    }

    /// Keeps `body`, answered to `key` with the ETag `etag`. Past
    /// `TAGGED_MAX` answers, the one kept longest ago goes.
    pub fn put_tag(&self, key: &str, etag: &str, body: bytes::Bytes) {
        let mut t = self.tagged.lock().unwrap_or_else(|e| e.into_inner());
        if t.by.len() >= TAGGED_MAX
            && !t.by.contains_key(key)
            && let Some(oldest) =
                t.by.iter()
                    .min_by_key(|(_, (_, _, n))| *n)
                    .map(|(k, _)| k.clone())
        {
            t.by.remove(&oldest);
        }
        let n = t.next;
        t.next += 1;
        t.by.insert(key.to_owned(), (etag.to_owned(), body, n));
    }

    /// How many REST answers are kept with their ETags.
    pub fn tags(&self) -> usize {
        let t = self.tagged.lock().unwrap_or_else(|e| e.into_inner());
        t.by.len()
    }
}
