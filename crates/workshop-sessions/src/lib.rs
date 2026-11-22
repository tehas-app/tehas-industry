//! The workshop's sessions: one pi per factory, what paces it, what it is
//! told and what is kept out of what it says. A session keeps its lines
//! through [`session::Keep`], which the workshop's store implements, so this
//! crate owns no store and serves no page.

pub mod ask;
pub mod feed;
pub mod leftovers;
pub mod line;
pub mod pacer;
pub mod relay;
pub mod rpc;
pub mod scratch;
pub mod scrub;
pub mod session;
pub mod shell;
pub mod shift;
