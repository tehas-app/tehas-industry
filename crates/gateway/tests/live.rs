//! What is in flight: the count, and the file the gate reads it from.

use gateway::live::{InFlight, Row};

fn row(caller: &str, pool: &str, model: &str, requests: u64) -> Row {
    Row {
        caller: caller.into(),
        pool: pool.into(),
        model: model.into(),
        requests,
    }
}

#[test]
fn nothing_open_is_no_rows() {
    assert_eq!(InFlight::default().rows(), vec![]);
}

#[test]
fn a_request_counts_until_it_is_let_go() {
    let live = InFlight::default();
    let a = live.open("acme-web", "main", Some("m"));
    let b = live.open("acme-web", "main", Some("m"));
    assert_eq!(live.rows(), vec![row("acme-web", "main", "m", 2)]);
    drop(a);
    assert_eq!(live.rows(), vec![row("acme-web", "main", "m", 1)]);
    drop(b);
    assert_eq!(live.rows(), vec![]);
}

#[test]
fn caller_pool_and_model_are_counted_apart() {
    let live = InFlight::default();
    let _open = [
        live.open("b", "main", Some("m")),
        live.open("a", "main", Some("n")),
        live.open("a", "main", Some("m")),
        live.open("a", "other", Some("m")),
    ];
    assert_eq!(
        live.rows(),
        vec![
            row("a", "main", "m", 1),
            row("a", "main", "n", 1),
            row("a", "other", "m", 1),
            row("b", "main", "m", 1),
        ]
    );
}

#[test]
fn a_request_with_no_model_counts_under_the_mark_the_totals_use() {
    let live = InFlight::default();
    let _open = live.open("a", "main", None);
    assert_eq!(live.rows(), vec![row("a", "main", "-", 1)]);
}

#[test]
fn a_model_a_caller_made_up_leaves_nothing_behind() {
    let live = InFlight::default();
    drop(live.open("a", "main", Some("made-up")));
    let _open = live.open("a", "main", Some("m"));
    assert_eq!(live.rows(), vec![row("a", "main", "m", 1)]);
}
