//! industry-workshop: one millwright per factory, shown as a chat beside the
//! factory's queue, and the landing page. The name is
//! `docs/plans/2026-11-07-workshop-rename.md`.

mod achievements_panel;
mod activity_panel;
mod alerts;
// Generated whole by `cargo xtask web`, with a preload list for every
// script; the pages use only some of them.
#[allow(dead_code)]
mod assets;
mod attach;
mod config;
mod console;
pub mod fragment;
mod issues_kept;
mod liveness_panel;
pub mod pages;
pub mod record;
pub mod report;
mod ticket_parts;
mod usage;
// The view list a part publishes and the reader of it, read by the list
// poll in `web::view_lists` (the parts of #2097).
pub(crate) mod view_list;
pub mod web;
mod wizard_api;

// The five modules kept public are what the workshop is to its readers: the
// web site, its pages, the fragments a part sends, the record it keeps and the
// report it files. The others are crate-private (#1985); the items the binary
// and the tests name are re-exported here by a named list, no glob. A name two
// private modules share takes its module word at the root.
pub use achievements_panel::{
    GROUP_MAX, Panel as AchievementsPanel, section as achievements_section,
};
pub use activity_panel::{LINE, line, section as activity_section};
pub use alerts::{banners, said};
pub use assets::{
    CHAT_CSS, CHAT_JS, CHAT_JS_IMPORTS, INDUSTRY_CHAT_TALK_RENDER_JS, KIT_CSS, KIT_JS, LANDING_JS,
    MILESTONES_JS, PAGES_CSS, SOLID_JS, STREAM_JS, SWAP_JS, THEME_BEESKNEES26_CSS,
    THEME_INDUSTRY_CSS, TICKET_CSS, TICKET_JS,
};
pub use attach::{Format, Images, Ocr, See, VISION_WAIT, Vision, format_of, read_document};
pub use config::{
    FactoryConfig, ObeyaBoot, factory_config, loopback, obeya_boot, reserved, secret, sender_keys,
};
pub use console::{CHUNK, Consoles, clean};
pub use issues_kept::IssuesKept;
pub use liveness_panel::panel;
pub use ticket_parts::{
    PARTS, SHAPED_NO_LOG, Sent, chat, github_url, head, logbook, parts, progress,
};
pub use usage::{
    Panel as UsagePanel, compact, keep_colours, live_of, live_parts, section as usage_section,
    slot_of,
};
pub use wizard_api::{
    Appended, Changed, MINTS_PER_HOUR, Reply, SHAPED, Token, Who, Withdrawn, may_close, reason_of,
    walk_back,
};
