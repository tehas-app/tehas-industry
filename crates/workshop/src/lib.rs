//! industry-workshop: one millwright per factory, shown as a chat beside the
//! factory's queue, and the landing page. The name is
//! `docs/plans/2026-11-07-workshop-rename.md`.

mod alerts;
mod annex_door;
mod config;
mod console;
pub mod fragment;
// What the Interface's program and the agent ask the workshop, each over a
// local socket of its own.
mod inside;
mod issues_kept;
// The people signed in through the Interface's program, by their handles.
mod people;
pub mod record;
pub mod report;
mod ticket_acts;
// The seam to the Interface, whose crates draw the pages.
mod ui;
mod user;
// The view list a part publishes and the reader of it, read by the list
// poll in `web::view_lists` (the parts of #2097).
pub(crate) mod view_list;
pub mod web;

// The five modules kept public are what the workshop is to its readers: the
// web site, its pages (the Interface's, through `ui`), the fragments a part
// sends, the record it keeps and the report it files. The others are
// crate-private (#1985); the items the binary and the tests name are
// re-exported here by a named list, no glob. A name two private modules share
// takes its module word at the root.
pub use alerts::said;
pub use annex_door::{AnnexAccess, AnnexDoors, annex_doors};
pub use config::{
    FactoryConfig, ObeyaBoot, factory_config, loopback, obeya_boot, reserved, secret, sender_keys,
};
pub use console::{CHUNK, Consoles, clean};
pub use inside::{
    ANNEX_SOCKET, AnnexSocket, DESCRIPTORS, HandedSockets, Handles, MillSocket, PROGRAM_SOCKET,
    PROGRAM_USER, ProgramSocket, ServedBy, handles_of, mill_path, mill_queue, mill_socket,
    mill_sockets, serve_annexes, serve_annexes_for, serve_mill, serve_program, sockets_to_serve,
};
pub use issues_kept::IssuesKept;
pub use people::{Moment, People};
pub use ticket_acts::{
    Appended, Changed, Reply, SHAPED, Who, Withdrawn, may_close, reason_of, walk_back,
};
pub use ui::assets::{
    CHAT_CSS, CHAT_JS, CHAT_JS_IMPORTS, INDUSTRY_CHAT_TALK_RENDER_JS, KIT_CSS, KIT_JS, LANDING_JS,
    MILESTONES_JS, PAGES_CSS, SOLID_JS, STREAM_JS, SWAP_JS, THEME_BEESKNEES26_CSS,
    THEME_INDUSTRY_CSS, TICKET_CSS, TICKET_JS,
};
pub use ui::ticket_parts::{PARTS, Sent, chat, logbook, parts, progress};
pub use ui::{ASSETS_DIR, pages};
pub use user::user_named;
