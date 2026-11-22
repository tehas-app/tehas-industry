//! The clock (`net::now`): seconds since the epoch.

#[test]
fn now_is_after_the_epoch() {
    assert!(net::now() > 1_700_000_000);
}
