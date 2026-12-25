//! The Incus backend's command lines: tehas runs as the factory's user,
//! with no shell between, and the standard error kept for the log is short.

use provision::{Incus, first_line};

#[test]
fn incus_runs_tehas_as_the_factory_user_without_a_shell() {
    let incus = Incus {
        user: "tehas".to_owned(),
        project: None,
    };
    let args = incus.args(
        "acme-web",
        &["limit", "set", "--reason", "industry: room given; $(x)"].map(str::to_owned),
    );
    assert_eq!(
        args,
        [
            "exec",
            "acme-web",
            "--cwd",
            "/home/tehas",
            "--",
            "/usr/sbin/runuser",
            "-u",
            "tehas",
            "--",
            "/home/tehas/tehas/bin/tehas",
            "limit",
            "set",
            "--reason",
            "industry: room given; $(x)",
        ]
    );
}

#[test]
fn stderr_is_kept_to_its_first_line() {
    assert_eq!(first_line(b"\n  tehas: bad\nmore\n"), "tehas: bad");
    assert_eq!(first_line(&[b'x'; 500]).len(), 200);
    assert_eq!(first_line(b""), "");
    // What a machine says is quoted on a terminal.
    assert_eq!(first_line(b"\x1b[2Jbad\x07\tend"), " [2Jbad \tend");
}

#[test]
fn incus_runs_tehas_refresh_as_the_factory_s_user() {
    let i = Incus {
        user: "tehas".to_owned(),
        project: None,
    };
    let args = i.refresh_pr_args("acme-web", 50).unwrap();
    assert_eq!(
        args,
        [
            "exec",
            "acme-web",
            "--cwd",
            "/home/tehas",
            "--",
            "/usr/sbin/runuser",
            "-u",
            "tehas",
            "--",
            "env",
            "HOME=/home/tehas",
            "PATH=/home/tehas/tehas/shim:/home/tehas/tehas/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            "/home/tehas/tehas/bin/tehas",
            "refresh",
            "--pr",
            "50",
            "--json",
        ]
    );
    assert_eq!(i.refresh_pr_args("acme-web", 0), None);
}

/// Every line the backend runs in a factory as its user: root starts its
/// first program by its whole path, and no `PATH` of the user's reaches
/// root before the switch.
#[test]
fn incus_starts_root_s_first_program_by_whole_path() {
    let i = Incus {
        user: "tehas".to_owned(),
        project: None,
    };
    let lines = [
        i.args("acme-web", &["status".to_owned()]),
        i.command_args("acme-web", &["true"]),
        i.disk_args("acme-web", true),
        i.clean_args("acme-web", false),
        i.refresh_pr_args("acme-web", 50).unwrap(),
        i.start_args("acme-web", 7).unwrap(),
    ];
    for argv in lines {
        let at = argv.iter().position(|w| w == "--").unwrap();
        assert!(argv[at + 1].starts_with('/'), "{argv:?}");
        assert!(!argv[..at].iter().any(|w| w == "--env"), "{argv:?}");
    }
}
