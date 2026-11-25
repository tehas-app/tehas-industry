//! The stand-ins for what the workshop reaches outside itself: the
//! assistant's tools' reads, and the factory's start order and its own
//! reads through the gate. Each is a trait, so tests can stand in, and each
//! is implemented beside its adapter (the gate). This is the one place I4
//! swaps for tehas's ports (plan `docs/plans/2026-11-21-coding-standard-v2.md`,
//! I7, "What waits for I4"). GitHub's web flow for a sign-in went to the
//! GitHub adapter's identity port in I4 slice 20a, and the milestones'
//! `Forge` to tehas's ports in slice 19 (`crate::milestones`).

use factory_api::OrderShow;
use factory_api::factory::{AnswerAsk, AnswerOutcome, QuestionOutcome};
use tehas_ports::WorkItem;

use crate::ticket_chat::Fut;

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
/// line, the skills of its plugins for the chat hosts, and the question a
/// ticket waits on; and a person's answer to it. A trait, so tests can
/// stand in.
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
    /// The factory's `tehas question <n> --json`: the question ticket `n`
    /// waits on and the choices it offers. One that cannot read it says so,
    /// and no choice is offered.
    fn question<'a>(&'a self, factory: &'a str, n: u64) -> Fut<'a, QuestionOutcome> {
        let _ = (factory, n);
        Box::pin(async { Err("this floor reads no question".to_owned()) })
    }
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
/// A ticket comes through the board (`tehas_ports::Board::work_item`, I4
/// slice 17); the factory's status and the gateway's tokens have no port,
/// so this stays for them.
pub trait Reads: Send + Sync {
    /// Ticket `n` of the page's project, as the board reads it; None when
    /// there is no such ticket.
    fn ticket(&self, n: u64) -> Fut<'_, Option<WorkItem>>;
    /// The factory's status, as its MCP server gives it.
    fn status(&self) -> Fut<'_, factory_api::mcp::StatusAnswer>;
    /// The tokens the gateway counted for ticket `n`, input and output, when
    /// the gate's usage has a row for it.
    fn tokens(&self, n: u64) -> Option<(u64, u64)>;
}
