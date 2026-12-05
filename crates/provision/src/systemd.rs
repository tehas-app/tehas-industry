//! systemctl's argv, in one place (IND-G5).
//!
//! A caller that runs a unit verb asks this to write the words: the
//! program, the verb, the flags, the unit. A caller that runs a verb with
//! no unit, a reload or a version question, asks for the same words minus
//! the unit. Callers that do not use it yet
//! are named in the `systemctl-argv` check's `why` in .tehas/architecture.toml:
//! those that hand the program to a `Runner` helper on its own, the one
//! that embeds the words in an ssh line, the `--user` verbs and the verbs
//! with no unit (a reload, a boot question).

/// `systemctl <verb> <flags> <unit>`: the words of a unit verb, the
/// program first, so a caller writes none of them. The parameters follow
/// the emitted order, verb, flags, unit.
pub fn argv<'a>(verb: &'a str, flags: &[&'a str], unit: &'a str) -> Vec<&'a str> {
    let mut words = vec!["systemctl", verb];
    words.extend_from_slice(flags);
    words.push(unit);
    words
}

/// `systemctl <verb> <flags>`: the words of a verb with no unit, a
/// daemon-reload or a version question, the program first, so a caller
/// writes none of them. The parameters follow the emitted order, verb,
/// flags.
pub fn argv_no_unit<'a>(verb: &'a str, flags: &[&'a str]) -> Vec<&'a str> {
    let mut words = vec!["systemctl", verb];
    words.extend_from_slice(flags);
    words
}

#[cfg(test)]
mod tests {
    use super::{argv, argv_no_unit};

    #[test]
    fn verb_flags_then_unit() {
        assert_eq!(
            argv("is-active", &["--quiet"], "caddy"),
            ["systemctl", "is-active", "--quiet", "caddy"],
        );
    }

    #[test]
    fn no_flags_keeps_three_words() {
        assert_eq!(argv("enable", &[], "ssh"), ["systemctl", "enable", "ssh"]);
    }

    #[test]
    fn a_flag_sits_between_verb_and_unit() {
        assert_eq!(
            argv("enable", &["--now"], "ssh"),
            ["systemctl", "enable", "--now", "ssh"],
        );
    }

    #[test]
    fn a_unitless_verb_keeps_two_words() {
        assert_eq!(
            argv_no_unit("daemon-reload", &[]),
            ["systemctl", "daemon-reload"],
        );
    }

    #[test]
    fn a_flag_sits_after_a_unitless_verb() {
        assert_eq!(
            argv_no_unit("is-system-running", &["--quiet"]),
            ["systemctl", "is-system-running", "--quiet"],
        );
    }
}
