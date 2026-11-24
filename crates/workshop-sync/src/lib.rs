//! The workshop's GitHub sync: each factory's queue, tickets, fields and
//! milestones kept in step with GitHub, the ticket chats and the assistant,
//! Obeya's answers, the passes beside the sessions, the store they keep,
//! and the board the passes write and the routes read. GitHub and the gate
//! are reached through the stand-ins of [`ports`], the one place I4 swaps.
//! The pages and routes are the workshop's.

pub mod achievements;
pub mod activity;
pub mod assistant;
pub mod board;
pub mod fields;
pub mod flow;
pub mod github;
pub mod liveness;
pub mod milestones;
pub mod news;
pub mod obeya;
pub mod ports;
pub mod progress;
pub mod store;
pub mod ticket_chat;
pub mod tickets;
mod typed;
pub mod watch;
