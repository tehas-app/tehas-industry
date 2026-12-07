//! systemctl's argv, in one place (IND-G5, #1978).
//!
//! Every caller that runs systemctl asks this to write the words: the
//! program, the verb, the flags, the units. A unit verb, a verb with no
//! unit (a reload, a version or boot question), a verb over several units
//! at once, and the user manager's verbs, whose `--user` sits before the
//! verb. A caller that hands the program to a `Runner` helper or a `Step`
//! on its own takes the first word as the program and the rest as its
//! arguments; one that runs it through ssh or in a machine puts the words
//! after its own.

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

/// `systemctl <verb> <flags> <units>`: a verb over several units at once,
/// the program first. The parameters follow the emitted order.
pub fn argv_units<'a>(verb: &'a str, flags: &[&'a str], units: &[&'a str]) -> Vec<&'a str> {
    let mut words = argv_no_unit(verb, flags);
    words.extend_from_slice(units);
    words
}

/// `systemctl --user <verb> <flags> <units>`: a verb of the user manager,
/// whose flag sits before the verb, the program first. The parameters
/// follow the emitted order after `--user`.
pub fn user_argv<'a>(verb: &'a str, flags: &[&'a str], units: &[&'a str]) -> Vec<&'a str> {
    let mut words = vec!["systemctl", "--user", verb];
    words.extend_from_slice(flags);
    words.extend_from_slice(units);
    words
}

#[cfg(test)]
mod tests {
    use super::{argv, argv_no_unit, argv_units, user_argv};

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

    // Each caller's words, pinned byte for byte to what it spelled before
    // it asked this module (#1978).

    #[test]
    fn caddy_steps_keep_their_words() {
        assert_eq!(
            argv_no_unit("daemon-reload", &[]),
            ["systemctl", "daemon-reload"]
        );
        assert_eq!(
            argv("restart", &[], "caddy"),
            ["systemctl", "restart", "caddy"]
        );
        assert_eq!(
            argv("enable", &["--now"], "caddy"),
            ["systemctl", "enable", "--now", "caddy"]
        );
        assert_eq!(
            argv("is-enabled", &["--quiet"], "caddy"),
            ["systemctl", "is-enabled", "--quiet", "caddy"]
        );
    }

    #[test]
    fn the_liveness_show_keeps_its_words() {
        assert_eq!(
            argv_units(
                "show",
                &["--property=ActiveState,NRestarts"],
                &[
                    "industry-workshop.service",
                    "industry-workshop-relay.service"
                ],
            ),
            [
                "systemctl",
                "show",
                "--property=ActiveState,NRestarts",
                "industry-workshop.service",
                "industry-workshop-relay.service",
            ],
        );
    }

    #[test]
    fn the_slice_question_keeps_its_words() {
        assert_eq!(
            argv_no_unit("show", &["tehas.slice", "-p", "MemoryMax", "--value"]),
            [
                "systemctl",
                "show",
                "tehas.slice",
                "-p",
                "MemoryMax",
                "--value"
            ],
        );
    }

    #[test]
    fn the_boot_question_keeps_its_words() {
        assert_eq!(
            argv_no_unit("is-system-running", &[]),
            ["systemctl", "is-system-running"],
        );
    }

    #[test]
    fn the_fleet_status_keeps_its_words() {
        assert_eq!(
            argv("is-active", &[], "industry-acme.service"),
            ["systemctl", "is-active", "industry-acme.service"],
        );
    }

    #[test]
    fn user_verbs_keep_their_words() {
        assert_eq!(
            user_argv("stop", &[], &["a.timer", "b.path"]),
            ["systemctl", "--user", "stop", "a.timer", "b.path"],
        );
        assert_eq!(
            user_argv("enable", &[], &["tehas-clean.timer"]),
            ["systemctl", "--user", "enable", "tehas-clean.timer"],
        );
        assert_eq!(
            user_argv("restart", &[], &["tehas-mcp.service"]),
            ["systemctl", "--user", "restart", "tehas-mcp.service"],
        );
        assert_eq!(
            user_argv("enable", &[], &[]),
            ["systemctl", "--user", "enable"]
        );
    }
}
