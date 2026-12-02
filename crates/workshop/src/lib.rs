//! industry-workshop: one millwright per factory, shown as a chat beside the
//! factory's queue, and the landing page. The name is
//! `docs/plans/2026-11-07-workshop-rename.md`.

pub mod achievements_panel;
pub mod activity_panel;
pub mod alerts;
pub mod assets;
pub mod attach;
pub mod config;
pub mod console;
pub mod fragment;
pub mod issues_kept;
pub mod liveness_panel;
pub mod pages;
pub mod record;
pub mod report;
pub mod ticket_parts;
pub mod usage;
// The view list a part publishes and the reader of it, read by the list
// poll in `web::view_lists` (the parts of #2097).
pub(crate) mod view_list;
pub mod web;
pub mod wizard_api;
