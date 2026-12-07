//! git's argv, in one place (IND-G5, #1978).
//!
//! A caller that runs git asks this to write the words: the program, then
//! the arguments. A caller whose git is a setting (remanufacture's and the
//! wizard's, which a test points at a fake) hands the program it was given
//! to [`with_program`], and its setting falls back to [`PROGRAM`].

/// The git program a caller runs when nothing names another.
pub const PROGRAM: &str = "git";

/// `git <args>`: the words of a git command, the program first, so a
/// caller writes none of it. The parameters follow the emitted order,
/// the arguments as a caller would spell them after the program. The
/// words are text (`str`) or, for a caller with a path that may not be
/// text, `OsStr`, so such a path is passed as it is, never made lossy.
pub fn argv<'a, W: ?Sized>(args: &[&'a W]) -> Vec<&'a W>
where
    str: AsRef<W>,
{
    with_program(PROGRAM.as_ref(), args)
}

/// `<program> <args>`: the words of a git command run as `program`, a git
/// the caller was given in place of [`PROGRAM`]. The words are text or
/// `OsStr`, as [`argv`]'s are.
pub fn with_program<'a, W: ?Sized>(program: &'a W, args: &[&'a W]) -> Vec<&'a W> {
    let mut words = vec![program];
    words.extend_from_slice(args);
    words
}

#[cfg(test)]
mod tests {
    use super::{PROGRAM, argv, with_program};
    use std::ffi::OsStr;

    #[test]
    fn a_clone_keeps_the_program_first() {
        assert_eq!(
            argv(&["clone", "--quiet", "https://example.test/r", "dest"]),
            ["git", "clone", "--quiet", "https://example.test/r", "dest"],
        );
    }

    #[test]
    fn no_arguments_is_the_program_alone() {
        assert_eq!(argv::<str>(&[]), ["git"]);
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

    // The three crates that had no path to the owner before it moved here
    // (#1978): millwright's read of a checkout's commit, remanufacture's
    // reads of a clone and the wizard's refresh of its checkout, each
    // pinned byte for byte to what it spelled before it asked this module.

    #[test]
    fn the_program_a_setting_falls_back_to_is_git() {
        assert_eq!(PROGRAM, "git");
        assert_eq!(argv::<str>(&[]), [PROGRAM]);
    }

    #[test]
    fn the_millwright_skills_commit_keeps_its_words() {
        assert_eq!(
            argv(&[
                OsStr::new("-C"),
                OsStr::new("/scripts"),
                OsStr::new("rev-parse"),
                OsStr::new("HEAD")
            ]),
            ["git", "-C", "/scripts", "rev-parse", "HEAD"].map(OsStr::new),
        );
    }

    #[test]
    fn a_path_that_is_not_text_is_passed_as_it_is() {
        use std::os::unix::ffi::OsStrExt;
        let dir = OsStr::from_bytes(b"/scripts-\xff");
        let words = argv(&[OsStr::new("-C"), dir, OsStr::new("rev-parse")]);
        assert_eq!(words[2].as_bytes(), b"/scripts-\xff");
        assert_eq!(words.len(), 4);
    }

    #[test]
    fn the_remanufacture_reads_keep_their_words() {
        let dir = OsStr::new("/clone");
        for program in [PROGRAM, "/fake/git"] {
            let program = OsStr::new(program);
            assert_eq!(
                with_program(
                    program,
                    &[
                        OsStr::new("-C"),
                        dir,
                        OsStr::new("rev-parse"),
                        OsStr::new("--is-shallow-repository")
                    ]
                ),
                [
                    program,
                    OsStr::new("-C"),
                    dir,
                    OsStr::new("rev-parse"),
                    OsStr::new("--is-shallow-repository")
                ],
            );
        }
    }

    #[test]
    fn the_wizard_refresh_keeps_its_words() {
        for program in [PROGRAM, "/fake/git"] {
            assert_eq!(
                with_program(
                    program,
                    &[
                        "-c",
                        "credential.helper=",
                        "clone",
                        "--depth",
                        "1",
                        "https://example.test/o/r.git",
                        "/w/r.tmp"
                    ]
                ),
                [
                    program,
                    "-c",
                    "credential.helper=",
                    "clone",
                    "--depth",
                    "1",
                    "https://example.test/o/r.git",
                    "/w/r.tmp"
                ],
            );
        }
    }
}
