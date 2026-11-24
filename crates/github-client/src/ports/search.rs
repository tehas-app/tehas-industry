//! `Tickets::search` on GitHub: the project's issues that hold a caller's
//! words, by GitHub's search, in its order of relevance (slice 12).
//!
//! The words are words, never GitHub's query syntax: a word that GitHub
//! could read as a qualifier, an operator or a group (`repo:x`, `-word`,
//! `AND`, `(`) is sent quoted, a quote of the caller's is dropped, and the query
//! always names this project and its issues alone. GitHub's tokens are
//! not the caller's words, so every hit is held to them again: a search of
//! titles keeps an issue whose title holds every word, a search of
//! everything one whose title or text does, ASCII case folded, as the
//! ports' laws read a hit. A hit of another project fails the read.
//!
//! The first `first` hits kept come back with `more` exact: pages are read
//! until one more than `first` is kept or GitHub's hits end, at most
//! `PAGES` pages, past which `more` says there may be more.

use std::num::NonZeroU32;

use serde::Deserialize;
use tehas_ports::{Got, Outcome, Refusal, TicketDigest, Took, Within};

use super::issue_reads::{INCONSISTENT, Items, MALFORMED, Page, Repo, Var};
use super::pools::Asked;
use super::tickets::{DigestNode, digest_fields};

/// The most pages one search reads: each kept hit may cost a page when
/// GitHub's tokens take more than the caller's words.
pub(crate) const PAGES: usize = 5;

/// The question of one page of hits.
pub(crate) fn search_question() -> String {
    format!(
        "query($q: String!, $first: Int!, $cursor: String) {{ search(query: $q, type: ISSUE, first: $first, after: $cursor) {{ pageInfo {{ hasNextPage endCursor }} nodes {{ __typename ... on Issue {{ number repository {{ nameWithOwner }} {} }} }} }} }}",
        digest_fields()
    )
}

/// The caller's words with every quote dropped, one space apart: what
/// is searched for and what a hit is held to. A quote is GitHub's syntax,
/// and a phrase of the caller's is its words.
pub(crate) fn words_of(words: &str) -> String {
    words
        .split_whitespace()
        .map(|w| w.replace('"', ""))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The query GitHub's search is sent for `words` (as `words_of` gives
/// them) in `project` (`owner/name`): `None` when there is no word.
pub(crate) fn query(
    project: &str,
    words: &str,
    within: Within,
    open: Option<bool>,
) -> Option<String> {
    let mut q = format!("repo:{project} is:issue");
    q.push_str(match within {
        Within::Titles => " in:title",
        Within::Everything => " in:title,body",
    });
    match open {
        Some(true) => q.push_str(" is:open"),
        Some(false) => q.push_str(" is:closed"),
        None => {}
    }
    let mut any = false;
    for w in words.split_whitespace() {
        any = true;
        q.push(' ');
        if syntax(w) {
            q.push('"');
            q.push_str(w);
            q.push('"');
        } else {
            q.push_str(w);
        }
    }
    any.then_some(q)
}

/// Whether GitHub could read `word` as more than a word: a qualifier, an
/// exclusion, an operator or a group.
fn syntax(word: &str) -> bool {
    word.contains([':', '(', ')', '\\'])
        || word.starts_with(['-', '+', '@', '#', '>', '<'])
        || ["AND", "OR", "NOT"]
            .iter()
            .any(|op| word.eq_ignore_ascii_case(op))
}

/// Whether `text` holds every word of `words`, ASCII case folded: the
/// ports' own reading of a hit.
pub(crate) fn holds(words: &str, text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    words
        .split_whitespace()
        .all(|w| text.contains(&w.to_ascii_lowercase()))
}

#[derive(Deserialize)]
struct Answer {
    data: Option<Found>,
}

#[derive(Deserialize)]
struct Found {
    search: Option<Page<Hit>>,
}

/// One hit: an issue, or anything else GitHub's search gave, which an
/// issue search never keeps.
#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum Hit {
    Issue(Box<IssueHit>),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct IssueHit {
    repository: Repo,
    #[serde(flatten)]
    digest: DigestNode,
}

impl Items {
    /// One page of hits for `q`, after `cursor`.
    fn search_page(&mut self, q: &str, first: usize, cursor: Option<String>) -> Got<Page<Hit>> {
        let vars = vec![
            ("q", Var::Text(q.to_owned())),
            ("first", Var::Int(first as u64)),
            ("cursor", cursor.map_or(Var::Null, Var::Text)),
        ];
        let answer = self.send(&search_question(), &vars)?;
        self.h.judged(&answer, Asked::Query)?;
        let read: Answer = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        read.data.and_then(|d| d.search).ok_or(MALFORMED)
    }

    /// `Tickets::search`. No word to search for is `Refused(Invalid)`,
    /// with nothing sent.
    pub(crate) fn search_of(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        let project = format!("{}/{}", self.h.shared.owner, self.h.shared.name);
        let words = words_of(words);
        let q = query(&project, &words, within, open).ok_or(Outcome::Refused(Refusal::Invalid))?;
        let wanted = first.get() as usize;
        let mut kept: Vec<TicketDigest> = Vec::new();
        let mut seen: Vec<u64> = Vec::new();
        let mut cursor: Option<String> = None;
        for page in 0..PAGES {
            // The first page asks only for what may be kept, and one more.
            let size = if page == 0 {
                (wanted + 1).min(super::issue_reads::PAGE)
            } else {
                super::issue_reads::PAGE
            };
            let hits = self.search_page(&q, size, cursor.take())?;
            let next = hits.next()?;
            for hit in hits.whole()? {
                let Hit::Issue(hit) = hit else {
                    continue;
                };
                if !hit
                    .repository
                    .name_with_owner
                    .eq_ignore_ascii_case(&project)
                {
                    return Err(INCONSISTENT);
                }
                if seen.contains(&hit.digest.number) {
                    return Err(INCONSISTENT);
                }
                seen.push(hit.digest.number);
                let digest = self.digest(&hit.digest)?;
                let held = match within {
                    Within::Titles => holds(&words, &digest.title),
                    Within::Everything => {
                        holds(&words, &format!("{}\n{}", digest.title, hit.digest.body))
                    }
                };
                if held {
                    kept.push(digest);
                }
            }
            if kept.len() > wanted || next.is_none() {
                let more = kept.len() > wanted;
                kept.truncate(wanted);
                let mut took = Took::default();
                took.items = kept;
                took.more = more;
                return Ok(took);
            }
            cursor = next;
        }
        // Past the pages read GitHub has more: there may be more kept.
        let mut took = Took::default();
        took.items = kept;
        took.more = true;
        Ok(took)
    }
}
