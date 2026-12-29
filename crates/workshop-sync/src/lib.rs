//! The workshop's GitHub sync: each factory's queue, tickets, fields and
//! milestones kept in step with GitHub, the ticket pages,
//! Obeya's answers, the passes beside the sessions, the store they keep,
//! and the board the passes write and the routes read. GitHub and the gate
//! are reached through the stand-ins of the ports module, the one place I4
//! swaps. The pages and routes are the workshop's.
//!
//! Four modules stay public: what is read of the open work
//! ([`open_work`]), the milestones ([`milestones`]), the ticket pages
//! ([`ticket_chat`]) and Obeya's answers ([`obeya`]). The others are
//! crate-private, and every item a reader names from them has a name here at
//! the root. Where two of them declare the same name, the root spells it with
//! its module's word (`BoardChange` and `ProgressChange`); each keeps its
//! declared name in its own module.

pub mod milestones;
pub mod obeya;
pub mod open_work;
pub mod ticket_chat;

mod activity;
mod board;
mod factory_reads;
mod factory_words;
mod failure;
mod fields;
mod flow;
mod holders;
mod liveness;
mod news;
mod ports;
mod progress;
mod standing;
mod store;
mod tickets;
mod watch;
mod whose_text;

pub use activity::{Act, Kept as ActivityKept, LATEST, is_action, memory_path, read};
pub use board::{
    Board, Book, Change as BoardChange, Known, Lines as BoardLines, Tab, Usage, read_live,
};
pub use factory_reads::{FactoryReads, Said, Unread};
pub use failure::{Failure, FailureKind, ReadError};
pub use fields::{
    Org, Report, Stopped, Write, cost, cycle_line, held_back, keep, kind_name, named, now, org,
    place, plan, seen,
};
pub use flow::{
    ANSWER_MAX, BODY_MAX, CUT, Event, answer, epoch, factory_events, merge, press_events,
    state_events, state_now, timeline_events,
};
pub use gate_client::{By, Place as GatePlace, Places};
pub use holders::{ASKED_MAX, Holders, Judged, judge, standing_of};
pub use liveness::due;
pub use news::{News, REPEAT_WINDOW};
pub use ports::{AnswerFault, Answering, Floor, Orders};
pub use progress::{
    Change as ProgressChange, Facts, Place, change_of_link, doing, line, ordinal, place_of,
};
pub use standing::{Seen, counted, edges, questions, report};
pub use store::{
    ChangeRow, ChatKind, ChatRow, CommentKey, Filed, HistoryRow, SAID_KEPT, SAID_KEYS_MAX,
    SENT_KEPT, Sent, Store, Whose,
};
pub use tickets::{LabelEvent, Read, history, record, unsure};
pub use watch::{
    Features, Gate, GateFloor, GateOrders, Hub, MISSED, NO_WATCH, Ordering, PullKeeper, SiteOf,
    TOKEN_EVERY, Watched, held_lines, held_says, keep_activity, keep_live, keep_milestones,
    keep_pull_token, keep_queue, keep_scratch, keep_status, keep_usage, noted_path,
    pull_keeper_step, pull_want, queue_pass, read_mark, refreshes_asked, unsure_lines, watch,
    write_mark,
};
pub use whose_text::Epics;
