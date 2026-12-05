//! git's argv, in one place (IND-G5).
//!
//! A caller that runs git asks this to write the words: the program, then
//! the arguments. Callers that do not use it yet are named in the
//! `git-argv` check's `why` in .tehas/architecture.toml: those that hand the
//! program to a `Runner` helper on its own, the four crates with no path
//! to provision, and xtask.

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
}
