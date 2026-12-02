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
// The reader is this lane's next PR, the list poll beside the fragment one
// (#2097); until it lands nothing outside the module's tests reads it.
#[allow(dead_code)] // read by web::view_lists once #2097 PR2 lands
pub(crate) mod view_list;
pub mod web;
pub mod wizard_api;
