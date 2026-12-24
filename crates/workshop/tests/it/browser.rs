//! The workshop's test pages in a headless browser: chat.js at a wide
//! window, ticket.js at a phone's width and at a wide one, as the pages ask.

use testing::browser::run_page;

#[test]
fn the_chat_page_passes_in_a_browser() {
    run_page("crates/workshop/assets/chat.test.html", 1280, 800);
}

#[test]
fn the_landing_page_passes_in_a_browser() {
    run_page("crates/workshop/assets/landing.test.html", 1280, 800);
}

#[test]
fn the_ticket_page_passes_at_a_phones_width() {
    let Some(v) = run_page("crates/workshop/assets/ticket.test.html", 390, 844) else {
        return;
    };
    assert!(v.report.ends_with("at 390px"), "{}", v.report);
}

#[test]
fn the_ticket_page_passes_at_a_wide_window() {
    let Some(v) = run_page("crates/workshop/assets/ticket.test.html", 1280, 800) else {
        return;
    };
    assert!(v.report.ends_with("at 1280px"), "{}", v.report);
}
