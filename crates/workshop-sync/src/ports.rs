//! The stand-ins for what the workshop reaches outside itself: GitHub as the
//! milestones, the ticket pages and the assistant's tools reach it, and the
//! factory's start order and its own reads through the gate. Each is a
//! trait, so tests can stand in, and each is implemented beside its adapter
//! (`Gh`, the gate). This is the one place I4 swaps for tehas's ports (plan
//! `docs/plans/2026-11-21-coding-standard-v2.md`, I7, "What waits for I4").
//!
//! One adapter is kept here: `GitHubSignIn`, GitHub's web flow behind the
//! sign-in's [`auth::SignIn`], until I4 moves it into the GitHub adapter.

use std::fmt;
use std::future::Future;
use std::sync::Arc;

use factory_api::OrderShow;
use factory_api::factory::{AnswerAsk, AnswerOutcome};
use queue::milestone::Closed;
use queue::ticket::{self, Step};
use serde_json::Value;
use workshop_auth as auth;

use crate::github::Gh;
use crate::milestones::{
    As, Base, Bump, Epic, Held, InRelease, Merge, Milestone, Opened, Pull, sort_of,
};
use crate::ticket_chat::Fut;

/// GitHub as the milestones read and write it.
pub trait Forge: Sync {
    /// Every milestone, open and closed.
    fn milestones(&self, repo: &str)
    -> impl Future<Output = Result<Vec<Milestone>, String>> + Send;
    fn tags(&self, repo: &str) -> impl Future<Output = Result<Vec<String>, String>> + Send;
    /// The open epics, read from GitHub now: what a person's press acts on.
    fn epics(&self, repo: &str) -> impl Future<Output = Result<Vec<Epic>, String>> + Send;
    /// The open epics for a background pass, which may come from a recent
    /// read of the same repository. A press never takes them from here: an
    /// edit made in GitHub since that read would not be in them.
    fn recent_epics(&self, repo: &str) -> impl Future<Output = Result<Vec<Epic>, String>> + Send {
        self.epics(repo)
    }
    /// The issues closed since `since`, seconds since the epoch.
    fn closed(
        &self,
        repo: &str,
        since: i64,
    ) -> impl Future<Output = Result<Vec<Closed>, String>> + Send;
    /// The closed issues a milestone holds, (number, title).
    fn closed_in(
        &self,
        repo: &str,
        milestone: u64,
    ) -> impl Future<Output = Result<Vec<(u64, String)>, String>> + Send;
    /// The closed issues a milestone holds, each with its kind of change.
    /// Without the issue types at hand, each is read by its title.
    fn closed_held(
        &self,
        repo: &str,
        milestone: u64,
    ) -> impl Future<Output = Result<Vec<Held>, String>> + Send {
        async move {
            Ok(self
                .closed_in(repo, milestone)
                .await?
                .into_iter()
                .map(|(issue, title)| Held {
                    issue,
                    kind: sort_of(None, &title),
                    title,
                })
                .collect())
        }
    }
    /// Makes an open milestone, and gives its number.
    fn make_milestone(
        &self,
        who: As<'_>,
        repo: &str,
        title: &str,
    ) -> impl Future<Output = Result<u64, String>> + Send;
    /// Renames a milestone, or opens or closes it.
    fn edit_milestone(
        &self,
        who: As<'_>,
        repo: &str,
        number: u64,
        title: Option<&str>,
        open: Option<bool>,
    ) -> impl Future<Output = Result<(), String>> + Send;
    fn set_milestone(
        &self,
        who: As<'_>,
        repo: &str,
        issue: u64,
        milestone: u64,
    ) -> impl Future<Output = Result<(), String>> + Send;
    /// The default branch's head and `paths` as they are on it.
    fn base(
        &self,
        repo: &str,
        paths: &[String],
    ) -> impl Future<Output = Result<Base, String>> + Send;
    /// Opens `bump` on a branch from `base` as `who`, a person or the App,
    /// and gives the pull request's number, head and address. A branch of
    /// the same name that holds industry's own bump, left by a pull request
    /// closed unmerged, is moved to the new one. One an open pull request
    /// uses, or one that is not such a bump, is refused.
    fn open_bump(
        &self,
        who: As<'_>,
        repo: &str,
        base: &Base,
        bump: &Bump,
    ) -> impl Future<Output = Result<Opened, String>> + Send;
    fn pull(&self, repo: &str, number: u64) -> impl Future<Output = Result<Pull, String>> + Send;
    /// Closes pull request `number` unmerged, as the App.
    fn close_pull(
        &self,
        repo: &str,
        number: u64,
    ) -> impl Future<Output = Result<(), String>> + Send;
    /// Every issue milestone `milestone` holds, open and closed, read from
    /// GitHub now: what industry decides a release on.
    fn members(
        &self,
        repo: &str,
        milestone: u64,
    ) -> impl Future<Output = Result<Vec<InRelease>, String>> + Send;
    /// Merges pull request `number` as the person, only while its head is
    /// `head`. Never with an administrator's bypass: GitHub's own rules of
    /// the branch hold.
    fn merge(
        &self,
        token: &str,
        repo: &str,
        number: u64,
        head: &str,
    ) -> impl Future<Output = Result<Merge, String>> + Send;
    /// Tags `sha` as the App. A tag that is already on `sha` is fine.
    fn tag(
        &self,
        repo: &str,
        tag: &str,
        sha: &str,
    ) -> impl Future<Output = Result<(), String>> + Send;
}

/// GitHub as the ticket page reaches it. A trait, so tests can stand in.
pub trait Issues: Send + Sync {
    /// Issue `n` of `repo`, in the shape of `github::ISSUE_QUERY`, as the
    /// App reads it; None when there is no such issue.
    fn issue<'a>(&'a self, repo: &'a str, n: u64) -> Fut<'a, Option<Value>>;
    /// Writes `step` to issue `n` as the person whose `token` it is, and
    /// returns the address of the comment it posted.
    fn write<'a>(
        &'a self,
        repo: &'a str,
        n: u64,
        step: &'a Step,
        token: &'a str,
    ) -> Fut<'a, String>;
    /// Saves `tick` on `repo`'s question comment as the person whose
    /// `token` it is, once a fresh read finds the comment still reads
    /// `tick.before`. The answer is the comment's address, or None when it
    /// changed and nothing was saved.
    fn tick<'a>(
        &'a self,
        repo: &'a str,
        tick: &'a ticket::Tick,
        token: &'a str,
    ) -> Fut<'a, Option<String>> {
        let _ = (repo, tick, token);
        Box::pin(async { Err("this tracker saves no tick".to_owned()) })
    }
}

/// The factory's start order, as the workshop reaches it (the gate's
/// `factory order <p>`). A trait, so tests can stand in. The gate adds
/// `--only` and its own reason to every order it sends.
pub trait Orders: Send + Sync {
    /// The factory's `tehas api --json`, for whether it has `start-order`.
    fn api(&self) -> Fut<'_, factory_api::Api>;
    /// `tehas order set --issues <issues> --only`, with no expiry, and what
    /// the factory then holds. The factory keeps it on disk until it is
    /// replaced or cleared.
    fn set<'a>(&'a self, issues: &'a [u64]) -> Fut<'a, OrderShow>;
    /// `tehas order clear`, and what the factory then holds. Industry sends
    /// it when its own ranking has nothing to say, so the factory goes back
    /// to starting ready issues by its own rule.
    fn clear(&self) -> Fut<'_, OrderShow>;
}

/// Why a factory gave no outcome to a person's answer: the gate's own
/// words, which [`Floor::answer`] hands on.
pub use gate_client::AnswerFault;

/// What [`Floor::answer`] gives: the factory's outcome, or why there is none.
pub type Answering<'a> = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<AnswerOutcome, AnswerFault>> + Send + 'a>,
>;

/// A factory's own reads through the gate: for the ticket page's progress
/// line, and the skills of its plugins for the chat hosts; and a person's
/// answer to a ticket's question. A trait, so tests can stand in.
pub trait Floor: Send + Sync {
    /// The factory's `tehas status --json`.
    fn status<'a>(&'a self, factory: &'a str) -> Fut<'a, factory_api::Status>;
    /// The factory's `tehas history --json --issue <n>`.
    fn history<'a>(&'a self, factory: &'a str, n: u64) -> Fut<'a, factory_api::History>;
    /// The factory's `tehas plugin skills --chat <chat> --json`.
    fn skills<'a>(
        &'a self,
        factory: &'a str,
        chat: factory_api::ChatHost,
    ) -> Fut<'a, factory_api::PluginSkills>;
    /// The factory's `tehas answer`, as the person `ask.by()` names: what it
    /// said. One that cannot answer says so, and nothing is recorded.
    fn answer<'a>(&'a self, factory: &'a str, ask: &'a AnswerAsk) -> Answering<'a> {
        let _ = (factory, ask);
        Box::pin(async {
            Err(AnswerFault::Failed(
                "this floor answers no question".to_owned(),
            ))
        })
    }
}

/// All the tools can reach. Reads only: there is nothing here to write with.
pub trait Reads: Send + Sync {
    /// Ticket `n` of the page's project, in the shape of
    /// `github::ISSUE_QUERY`; None when there is no such ticket.
    fn ticket(&self, n: u64) -> Fut<'_, Option<Value>>;
    /// The factory's `factory_status`.
    fn status(&self) -> Fut<'_, Value>;
    /// The tokens the gateway counted for ticket `n`, input and output, when
    /// the gate's usage has a row for it.
    fn tokens(&self, n: u64) -> Option<(u64, u64)>;
}

/// GitHub's web flow, the sign-in's [`auth::SignIn`]: its authorize page,
/// and a code traded for the person's token and then their login, as the
/// App's client from the settings and the secrets.
pub struct GitHubSignIn {
    /// Where people sign in: `https://github.com`, or a test's fake.
    pub web: String,
    pub client_id: String,
    pub client_secret: String,
    /// The client that trades the code and asks who signed in.
    pub gh: Arc<Gh>,
}

impl auth::SignIn for GitHubSignIn {
    fn authorize_url(&self, site: &str, state: &str) -> String {
        format!(
            "{}/login/oauth/authorize?client_id={}&redirect_uri={}&state={state}&allow_signup=false",
            self.web.trim_end_matches('/'),
            auth::form(&self.client_id),
            auth::form(&auth::callback(site)),
        )
    }

    fn exchange<'a>(&'a self, code: &'a str) -> auth::Exchange<'a> {
        Box::pin(async move {
            let token = self
                .gh
                .user_token(&self.web, &self.client_id, &self.client_secret, code)
                .await?;
            let login = self.gh.user_login(&token).await?;
            Ok(auth::Person::new(login, token))
        })
    }
}

// The secret is left out (rule 5).
impl fmt::Debug for GitHubSignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubSignIn")
            .field("client_id", &self.client_id)
            .field("web", &self.web)
            .finish_non_exhaustive()
    }
}
