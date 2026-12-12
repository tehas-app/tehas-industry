//! The journal lines `industry factory drain`, `undrain` and `start` leave
//! from the command line.

/// `industry factory <verb> acme-web` on the example settings, with a
/// `logger` that writes to a file of the test's and an `incus` that refuses
/// everything: its exit code and what it wrote to the journal.
fn factory(verb: &str) -> (i32, String) {
    use std::os::unix::fs::PermissionsExt as _;
    let d = testing::TestDir::new("industry-journal");
    let journal = d.join("journal");
    let logger = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
        journal.display()
    );
    let incus = "#!/bin/sh\necho 'Error: not allowed in this test' >&2\nexit 1\n";
    for (name, text) in [("logger", logger.as_str()), ("incus", incus)] {
        let path = d.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let dir = testing::TestDir::new("journal-command-example");
    // A copy with a listener certificate that reads: the command whose
    // `--repo` this is loads the settings, and the example names its
    // certificate at a host path no test host has.
    testing::copy_example(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &dir,
        settings::adapter_cert_set,
    );
    let example = std::path::PathBuf::from(dir.path());
    std::mem::forget(dir);
    let path = std::env::var("PATH").unwrap_or_default();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["factory", verb, "acme-web", "--repo"])
        .arg(&example)
        .env("PATH", format!("{}:{path}", d.display()))
        .output()
        .expect("the command runs");
    let written = std::fs::read_to_string(&journal).unwrap_or_default();
    (out.status.code().unwrap_or(-1), written)
}

#[test]
fn a_drain_or_undrain_from_the_command_line_leaves_its_line_in_the_journal() {
    for verb in ["drain", "undrain"] {
        let (code, written) = factory(verb);
        assert_eq!(code, 1, "the test's incus refuses: {written}");
        let texts: Vec<_> = written
            .lines()
            .map(|l| {
                let rest = l
                    .strip_prefix("-t industry-factory -- ")
                    .unwrap_or_else(|| panic!("tagged: {written}"));
                let (at, text) = rest.split_once(' ').unwrap();
                chrono::DateTime::parse_from_rfc3339(at).unwrap_or_else(|e| panic!("{at}: {e}"));
                text
            })
            .collect();
        assert_eq!(texts.len(), 2, "started, then the outcome: {written}");
        // On the host before the drain waits: a Ctrl-C there still leaves it.
        assert_eq!(texts[0], format!("factory {verb} acme-web: started"));
        let text = texts[1];
        assert!(
            text.starts_with(&format!("factory {verb} acme-web: stopped: ")),
            "{text}"
        );
        assert!(text.contains("not allowed in this test"), "{text}");
    }
}

#[test]
fn a_start_from_the_command_line_leaves_no_journal_line() {
    let (_, written) = factory("start");
    assert!(written.is_empty(), "{written}");
}
