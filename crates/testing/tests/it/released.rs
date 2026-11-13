//! `take_released`: a lock let go is taken once it is free.

use std::cell::Cell;

#[test]
fn it_tries_again_until_the_take_succeeds() {
    let tries = Cell::new(0);
    let got = testing::take_released(|| {
        tries.set(tries.get() + 1);
        if tries.get() < 3 {
            Err("held")
        } else {
            Ok(tries.get())
        }
    });
    assert_eq!(got, Ok(3));
}

#[test]
fn a_free_lock_is_taken_at_the_first_try() {
    let tries = Cell::new(0);
    let got: Result<(), ()> = testing::take_released(|| {
        tries.set(tries.get() + 1);
        Ok(())
    });
    assert_eq!(got, Ok(()));
    assert_eq!(tries.get(), 1);
}
