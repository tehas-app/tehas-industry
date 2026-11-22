//! A factory's machine and what industry keeps of it: the factory made
//! (`create`, with the `Runner` that runs each step and the `System` that
//! runs them on this host) or moved in (`adopt`), drained, upgraded, started
//! and stopped (`lifecycle`), its hold, its journal lines, its disk guard,
//! its archive, analytics and history, the Incus backend, the GitHub reads
//! of an install, and the host's layout. The industry binary passes in its
//! own version where an install writes it, so nothing here reads one of its
//! own (plan, I7 step 10).

pub mod adopt;
pub mod analytics;
pub mod archive;
pub mod backend;
pub mod create;
pub mod disk;
pub mod github;
pub mod history;
pub mod hold;
pub mod journal;
pub mod layout;
pub mod lifecycle;
