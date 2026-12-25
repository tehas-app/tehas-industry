//! One view of the settings per consumer: a narrow type built from a loaded
//! [`Settings`](crate::Settings) that holds only what that consumer reads
//! (plan `2026-11-21-coding-standard-v2.md`, I7 step 16). A consumer loads
//! the settings, says their notes, builds its view and reads nothing else.
//!
//! A section has its loaded type here too, in the module of the consumer
//! that reads it whole. `Settings` still names it in a public field until
//! every consumer is on a view and the fields close. Another crate that asks
//! only whether the section is there asks an accessor of `Settings`
//! ([`Settings::obeya_on`](crate::Settings::obeya_on)), which stays when the
//! fields close.

pub mod annex;
mod archive;
mod disk;
mod fleet;
mod listener;
mod names;
mod obeya;
mod push;
mod reach;
mod sandbox;
mod upstream;
#[cfg(test)]
mod upstream_tests;
mod workshop;

pub use archive::{Section as ArchiveSection, WAREHOUSE_ARCHIVE_KEY, Warehouse};
pub use disk::{Line, Section as DiskSection};
pub use fleet::{Fleet, Industry};
pub use listener::{
    LISTENER_CERT_KEY_PATH, LISTENER_CERT_PATH, LISTENER_LOOPBACK, LISTENER_NAME, LISTENER_PORT,
    listener_of,
};
pub use names::{ObeyaNames, Sites, WorkshopNames};
pub use obeya::{Gateway, Memory, Obeya, Section as ObeyaSection, Workshop};
pub(crate) use push::{HOST_ADDR, HOST_ADDR_ANY, apps_in_env, own_refused};
pub use push::{
    MAX_CYCLES, MCP_KEYS, Pushed, acting_app_id, files, instance_env, mcp_readers, model_key_env,
    models, providers, redacted, relay_models, secret_names, with_lines,
};
pub use reach::{Named, Place, Purpose, Row, RowId, credential_row, row_id, rows};
pub use sandbox::Sandbox;
pub(crate) use sandbox::{IDLE_DEFAULT as SANDBOX_IDLE_DEFAULT, Section as SandboxSection};
pub(crate) use upstream::is_host_name;
#[cfg(test)]
pub(crate) use upstream::{
    ClientReader, Owners, client_files, open_client_file, open_client_under, open_under,
};
pub(crate) use upstream::{Names as ServerNames, plain_text, server_cert, upstream_in_env};
pub use upstream::{adapter_upstream, spki_sha256};
#[cfg(test)]
use upstream::{is_path, is_pins, is_upstream, pins_value, upstream_value};
pub use workshop::{
    Endpoint, endpoints, millwright_repos, workshop_millwright_repos, workshop_repos,
};
