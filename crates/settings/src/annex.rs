//! One module owns what industry knows about annexes: the registry, the
//! names, the keys, the grants and the pins (#2259, epic #2155 item 1).
//!
//! An annex is one of our plants that industry includes: Obeya today, and
//! only Obeya until a second one comes (#2260). Every other crate asks
//! this module rather than naming an annex itself: the architecture check
//! `annex-names` counts the names outside this file and the count can
//! only fall.
//!
//! What lives here is the knowledge, not the settings: the `[obeya]`
//! section type is [`view::obeya`](crate::view::obeya) as ever, and the
//! container's recipe is service-containers' own; both read their names
//! from here. Routes (`/obeya/...`), the `tehas-obeya` project name and
//! the frozen 2.0 names are not annex names in the sense of this module:
//! they move when the epic's items 5 and 10 land, through #2260 and
//! #2261.

/// The annexes industry knows, by name. The registry's whole shape: a
/// second annex joins here, at #2260, and nothing else is a list of
/// annexes anywhere else.
pub const NAMES: &[&str] = &["obeya"];

/// Obeya's name: the annex name in the registry, the container's name and
/// the user that runs its service. No project may take it (it is also the
/// name `industry obeya create` matches, until the epic's item 3 renames
/// that verb to `annex apply`).
pub const NAME: &str = "obeya";

/// The variable in industry's secrets that holds the key Obeya sends the
/// workshop with each request. One key per annex (epic item 4 gives every
/// annex such a variable); this is Obeya's.
pub const OBEYA_KEY: &str = "INDUSTRY_OBEYA_KEY";

/// The header an annex's request names itself with at the workshop's
/// edge, next to its key.
pub const OBEYA_HEADER: &str = "x-industry-obeya";

/// Obeya's section in `industry.toml`, as a person writes it. Sentences
/// that name the section build it from this, never from a literal.
pub const OBEYA_SECTION: &str = "[obeya]";

/// The per-annex limits section, as [`OBEYA_SECTION`]'s child.
pub const OBEYA_LIMITS: &str = "[obeya.limits]";

/// The release pin section: the tag of the plant to run and the file of
/// its public key, present when industry runs the plant (epic item 2).
/// Sentences name it from here.
pub const OBEYA_RELEASE: &str = "[obeya.release]";

/// Obeya's flag under `[workshop]`: the per-factory switch, whose
/// factory's own value wins, as every `[workshop]` flag does.
pub const OBEYA_FLAG: &str = "obeya";

/// Whether `name` names an annex. Every read of a name a person or
/// another crate supplies asks this, not a literal.
pub fn is_name(name: &str) -> bool {
    NAMES.contains(&name)
}

/// The key variable of annex `name`, when this module knows it.
pub fn key_of(name: &str) -> Option<&'static str> {
    if name == NAME { Some(OBEYA_KEY) } else { None }
}

/// The header of annex `name`, when this module knows it.
pub fn header_of(name: &str) -> Option<&'static str> {
    if name == NAME {
        Some(OBEYA_HEADER)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{NAME, NAMES, OBEYA_HEADER, OBEYA_KEY, header_of, is_name, key_of};

    #[test]
    fn the_registry_holds_the_one_annex() {
        assert_eq!(NAMES, &[NAME]);
        assert!(is_name(NAME));
        assert!(!is_name("yokoten"));
        assert!(!is_name(""));
    }

    #[test]
    fn the_key_and_the_header_belong_to_the_named_annex_alone() {
        assert_eq!(key_of(NAME), Some(OBEYA_KEY));
        assert_eq!(header_of(NAME), Some(OBEYA_HEADER));
        assert_eq!(key_of("yokoten"), None);
        assert_eq!(header_of("nobody"), None);
    }
}
