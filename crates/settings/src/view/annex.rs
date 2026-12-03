//! One module owns what industry knows about annexes: the names, the key,
//! the header and the pins (#2259, epic #2155 item 1).
//!
//! An annex is one of our plants that industry includes: Obeya today, and
//! only Obeya until a second one comes (#2260). Every other crate asks
//! this module rather than naming an annex itself: the architecture check
//! `annex-names` counts the names outside this file, at a floor with a
//! written owner each, and the count can only fall.
//!
//! What lives here is the knowledge, not the settings: the `[obeya]`
//! section type is [`obeya`](super::obeya) as ever, and the container's
//! recipe is service-containers' own; both read their names from here.
//! Routes (`/obeya/...`), the `tehas-obeya` project name and the frozen
//! 2.0 names are not annex names in the sense of this module: they move
//! when the epic's items 5 and 10 land, through #2260 and #2261. The
//! registry as a list, with grants and per-annex keys, comes with #2260
//! and #2261; today the registry is this file's consts, and it holds one
//! annex.

/// Obeya's name: the annex name, the container's name and the user that
/// runs its service. No project may take it. It is also the verb
/// `industry obeya create` answers to, until the epic's item 3 renames
/// that verb to `annex apply`.
pub const NAME: &str = "obeya";

/// The variable in industry's secrets that holds the key Obeya sends the
/// workshop with each request. One key per annex (the epic's item 4 gives
/// every annex such a variable); this is Obeya's. It reaches the root as
/// `settings::OBEYA_KEY`, its 2.0 path.
pub(crate) const OBEYA_KEY: &str = "INDUSTRY_OBEYA_KEY";

/// The header an annex's request names itself with at the workshop's
/// edge, next to its key.
pub const OBEYA_HEADER: &str = "x-industry-obeya";

/// Obeya's section in `industry.toml`, as a person writes it. Sentences
/// that name the section build it from this, never from a literal.
pub const OBEYA_SECTION: &str = "[obeya]";

/// The release pin section: the tag of the plant to run and the file of
/// its public key, present when industry runs the plant (epic item 2).
/// Sentences name it from here.
pub const OBEYA_RELEASE: &str = "[obeya.release]";

/// Obeya's flag under `[workshop]`: the per-factory switch, whose
/// factory's own value wins, as every `[workshop]` flag does.
pub(crate) const OBEYA_FLAG: &str = "obeya";

#[cfg(test)]
mod tests {
    use super::{NAME, OBEYA_HEADER, OBEYA_RELEASE, OBEYA_SECTION};

    #[test]
    fn the_section_names_are_the_annex_name_in_its_dress() {
        // The section and the pin are the annex's name in their brackets;
        // a reader that knows the name knows where to look, and a rename
        // of the annex cannot leave a section behind.
        assert_eq!(OBEYA_SECTION, format!("[{}]", NAME));
        assert_eq!(OBEYA_RELEASE, format!("[{}.release]", NAME));
        assert_eq!(OBEYA_HEADER, format!("x-industry-{}", NAME));
    }
}
