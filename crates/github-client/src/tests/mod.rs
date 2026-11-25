//! The crate's own tests of what it keeps to itself: the transport and
//! GitHub's rate limit headers. They were integration tests (tests/it)
//! until I4 slice 23 made these modules and items the crate's own, as
//! nothing outside it uses them. Their assertions are the same; the
//! transport's ask a path of no GitHub API, since the transport reads none.

mod http;
mod meter;
