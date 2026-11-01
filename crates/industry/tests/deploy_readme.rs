//! The order of the concierge's steps in `deploy/README.md`. A wrong order
//! there stops a running service, and no other test reads that text.

const README: &str = include_str!("../../../deploy/README.md");

/// The README's text from `heading` to the next heading of that level, with
/// every run of blanks as one space, so a line wrap changes nothing.
fn section(heading: &str) -> String {
    let (_, rest) = README
        .split_once(&format!("{heading}\n"))
        .unwrap_or_else(|| panic!("no {heading:?}"));
    let level = heading.split(' ').next().unwrap();
    let end = rest.find(&format!("\n{level} ")).unwrap_or(rest.len());
    rest[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `upgrade` leaves the chat's container alone, and the chat loads the settings
/// from its own clone with its own program at each start. A chat older than
/// `[concierge]` that pulls the merge exits 78 at its next start and goes on
/// doing so until `chat create` gives it the new program.
#[test]
fn the_chat_gets_the_new_program_before_concierge_is_merged() {
    let steps = section("### Turning it on");
    let upgrade = steps.find("`sudo industry upgrade`").expect("the upgrade");
    let chat = steps
        .find("`sudo industry chat create`")
        .expect("no step gives the chat the new program");
    let merge = steps.find("Add `[concierge]`").expect("the merge");
    assert!(upgrade < chat && chat < merge, "{upgrade} {chat} {merge}");
}

#[test]
fn the_steps_say_what_a_chat_left_behind_does() {
    let why = section("### The chat and step 3");
    for needed in [
        "exits 78",
        "every 30 seconds",
        "`sudo industry chat create`",
    ] {
        assert!(why.contains(needed), "{needed:?} is missing");
    }
}
