//! `Tickets::filed_by` on GitHub (I4 slice 20b): the issues an account
//! opened since a time, so a press whose answer was lost finds the issue it
//! made. The account's login is read by its id, then REST's list of the
//! issues it opened (`creator`, every state, newest created first), page
//! by page until one older than `since`. A pull request is no ticket and
//! is left out. The answer is oldest first, as `list` is.
//!
//! Past `bound` it is `Unread(Cut)`, never a short list, and so is a list
//! longer than `PAGES` pages. An issue the list gives of another account
//! is `Unread(Inconsistent)`: GitHub's own filter did not hold.

use serde::Deserialize;
use tehas_ports::{AccountId, At, Bound, Filed, Got, Outcome, Unread, Whole};

use super::identity::id_of;
use super::issue_reads::{Items, at};
use super::marker_text;
use super::tickets::ticket_key;
use crate::encoded;

/// The most a page of GitHub's holds.
const PER: usize = 100;

/// The most pages read before the list is said to be cut.
const PAGES: u32 = 10;

/// An issue as REST's list of a repository's issues gives it.
#[derive(Deserialize)]
struct Listed {
    number: u64,
    title: String,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    created_at: String,
    user: Opener,
    #[serde(default)]
    pull_request: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Opener {
    id: u64,
}

/// The path of page `page` of the issues `login` opened on `owner/name`.
pub(crate) fn filed_path(owner: &str, name: &str, login: &str, page: u32) -> String {
    format!(
        "/repos/{owner}/{name}/issues?creator={}&state=all&sort=created&direction=desc&per_page={PER}&page={page}",
        encoded(login)
    )
}

impl Items {
    /// The issues `by` opened at or after `since`, oldest first.
    pub(super) fn filed_by_of(
        &mut self,
        by: &AccountId,
        since: At,
        bound: Bound,
    ) -> Got<Whole<Filed>> {
        let id = id_of(by)?;
        let login = self.h.login_of_id(id)?;
        let (owner, name) = (self.h.shared.owner.clone(), self.h.shared.name.clone());
        let want = bound.get() as usize;
        let mut found = Vec::new();
        for page in 1..=PAGES {
            let read: Vec<Listed> = self.h.rest_read(filed_path(&owner, &name, &login, page))?;
            let short = read.len() < PER;
            let mut older = false;
            for i in read {
                if at(&i.created_at)? < since {
                    older = true;
                    break;
                }
                if i.pull_request.is_some() {
                    continue;
                }
                if i.user.id != id {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                let key = ticket_key(i.number)?;
                let body = i.body.as_deref().unwrap_or("");
                let text = marker_text::read(body, key.same_item()).text;
                let link = self.issue_link(&i.html_url, i.number)?;
                let mut filed = Filed::new(key, link);
                filed.title = i.title;
                filed.first_line = text.lines().next().unwrap_or("").to_owned();
                found.push(filed);
                if found.len() > want {
                    return Err(Outcome::Unread(Unread::Cut));
                }
            }
            if older || short {
                found.reverse();
                return Ok(Whole::new(found));
            }
        }
        Err(Outcome::Unread(Unread::Cut))
    }
}
