//! `assets/concierge.test.html` in a headless browser: concierge.js against
//! a stand-in server.

#[test]
fn the_concierge_page_passes_in_a_browser() {
    testing::browser::run_page("crates/concierge/assets/concierge.test.html", 1024, 800);
}
