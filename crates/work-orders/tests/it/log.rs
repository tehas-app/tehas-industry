//! The log of a work order.

use crate::support::{dir, made, new, side, ticket};

#[test]
fn a_line_cannot_be_changed_or_taken_out() {
    let d = dir();
    let mut store = made(&d);
    let id = new(&mut store, &ticket("a/x#12", None)).id;
    let side = side(&d);
    side.execute(
        "INSERT INTO work_order_log SELECT work_order, 9, at, 'ran', 'the-key', '{}' FROM work_order_log",
        [],
    )
    .unwrap();
    let before = store.log(&id).unwrap();
    for by_hand in [
        "UPDATE work_order_log SET what = 'something else'",
        "DELETE FROM work_order_log",
        "INSERT OR REPLACE INTO work_order_log
           SELECT work_order, seq, at, 'something else', source_key, detail FROM work_order_log",
        "INSERT OR REPLACE INTO work_order_log
           SELECT work_order, seq + 1, at, what, 'the-key', detail FROM work_order_log",
    ] {
        let e = side.execute(by_hand, []).unwrap_err().to_string();
        assert!(e.contains("append only"), "{by_hand}: {e}");
    }
    assert_eq!(store.log(&id).unwrap(), before);
}
