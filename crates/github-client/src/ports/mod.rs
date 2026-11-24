//! Industry's GitHub adapter of tehas's ports, grown here in place of the
//! raw calls (plan, I4). Private: what it answers is tehas-ports' types.

// No caller until the adapter's `Site` (I4, slice 2) names marks with it.
#[cfg_attr(not(test), expect(dead_code))]
mod words;
// No caller until a consumer is wired to the ledger, its health and its
// notices (I4, slice 13).
#[cfg_attr(not(test), expect(dead_code))]
mod health;
#[cfg_attr(not(test), expect(dead_code))]
mod ledger;
#[cfg_attr(not(test), expect(dead_code))]
mod notices;
