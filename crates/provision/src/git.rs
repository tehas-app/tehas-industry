//! git's argv, in one place (IND-G5).
//!
//! A caller that runs git asks this to write the words: the program, then
//! the arguments. Callers that do not use it yet are named in the
//! `git-argv` check's `why` in .tehas/architecture.toml: the three crates
//! with no path to provision (millwright, remanufacture, wizard).

/// `git <args>`: the words of a git command, the program first, so a
/// caller writes none of it. The parameters follow the emitted order,
/// the arguments as a caller would spell them after the program.
pub fn argv<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut words = vec!["git"];
    words.extend_from_slice(args);
    words
}

#[cfg(test)]
mod tests {
    use super::argv;

    #[test]
    fn a_clone_keeps_the_program_first() {
        assert_eq!(
            argv(&["clone", "--quiet", "https://example.test/r", "dest"]),
            ["git", "clone", "--quiet", "https://example.test/r", "dest"],
        );
    }

    #[test]
    fn no_arguments_is_the_program_alone() {
        assert_eq!(argv(&[]), ["git"]);
    }

    #[test]
    fn a_dash_c_directory_sits_before_the_verb() {
        assert_eq!(
            argv(&[
                "-C", "pi-rukas", "fetch", "--quiet", "--tags", "--force", "origin"
            ]),
            [
                "git", "-C", "pi-rukas", "fetch", "--quiet", "--tags", "--force", "origin"
            ],
        );
    }

    #[test]
    fn a_dash_c_config_sits_before_the_verb() {
        assert_eq!(
            argv(&[
                "-c",
                "core.sshCommand=ssh -i /k",
                "ls-remote",
                "url",
                "HEAD"
            ]),
            [
                "git",
                "-c",
                "core.sshCommand=ssh -i /k",
                "ls-remote",
                "url",
                "HEAD"
            ],
        );
    }

    // Each caller's words, pinned byte for byte to what it spelled before
    // it asked this module (#1978): xtask's reads of a checkout and of the
    // vendored repository, its quick run's questions, and the workshop's
    // read of the settings clone's origin.

    #[test]
    fn xtask_words_keep_their_order() {
        assert_eq!(
            argv(&[
                "-C",
                "d",
                "rev-parse",
                "--verify",
                "--quiet",
                "HEAD^{commit}"
            ]),
            [
                "git",
                "-C",
                "d",
                "rev-parse",
                "--verify",
                "--quiet",
                "HEAD^{commit}"
            ],
        );
        assert_eq!(
            argv(&["ls-remote", "u", "refs/tags/v1", "refs/tags/v1^{}"]),
            ["git", "ls-remote", "u", "refs/tags/v1", "refs/tags/v1^{}"],
        );
        assert_eq!(
            argv(&["init", "-q", "--bare", "s"]),
            ["git", "init", "-q", "--bare", "s"]
        );
        assert_eq!(
            argv(&["-C", "s", "cat-file", "-e", "c^{commit}"]),
            ["git", "-C", "s", "cat-file", "-e", "c^{commit}"],
        );
        assert_eq!(
            argv(&["diff", "--name-only", "base"]),
            ["git", "diff", "--name-only", "base"]
        );
    }

    #[test]
    fn the_settings_origin_keeps_its_words() {
        assert_eq!(
            argv(&["-C", "/s", "remote", "get-url", "origin"]),
            ["git", "-C", "/s", "remote", "get-url", "origin"],
        );
    }
}
