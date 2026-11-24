//! Industry's GitHub adapter of tehas's ports, grown here in place of the
//! raw calls (plan, I4). Private: what it answers is tehas-ports' types.

// `legacy` reads labels and the blocked marker's word through it (I4,
// slice 6); the rest has no caller until the adapter's `Site` (slice 2)
// names marks with it.
#[cfg_attr(not(test), expect(dead_code))]
pub(crate) mod words;
// No caller until a consumer is wired to the ledger, its health and its
// notices (I4, slice 13).
#[cfg_attr(not(test), expect(dead_code))]
mod health;
#[cfg_attr(not(test), expect(dead_code))]
mod ledger;
#[cfg_attr(not(test), expect(dead_code))]
mod notices;
