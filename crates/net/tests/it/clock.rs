//! The clock (`web_kit::now`): seconds since the epoch.

#[test]
fn now_is_after_the_epoch() {
    assert!(web_kit::now() > 1_700_000_000);
}
