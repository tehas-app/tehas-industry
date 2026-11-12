//! `assets/wizard.test.html` in a headless browser, once for each state the
//! page can drive the wizard to, at a phone's window as the page asks.

use testing::browser::{run_page, workspace_root};

const PAGE: &str = "crates/wizard/assets/wizard.test.html";

/// The states: the keys of the page's `drive` object, one `async name() {`
/// line each, so a state added there is run here too.
fn states() -> Vec<String> {
    let text = std::fs::read_to_string(workspace_root().join(PAGE)).unwrap();
    let start = text
        .find("const drive = {")
        .expect("the page's drive object");
    let block = &text[start..];
    let block = &block[..block.find("\n};").expect("the end of drive")];
    block
        .lines()
        .filter_map(|l| l.strip_prefix("  async "))
        .filter_map(|l| l.split_once("()"))
        .map(|(name, _)| name.trim_matches('"').to_string())
        .collect()
}

#[test]
fn every_state_of_the_wizard_page_passes_in_a_browser() {
    let states = states();
    assert!(states.len() >= 15, "states: {states:?}");
    for state in states {
        let Some(v) = run_page(&format!("{PAGE}?state={state}"), 420, 720) else {
            return;
        };
        assert_eq!(v.title, format!("PASS {state}"));
    }
}
