//! The fake host answers by the start of a line, and hands back what `tee`
//! was given.

use std::path::Path;
use std::time::Duration;

use testing::fake_host::Host;

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_longest_start_answers() {
    let h = Host::default();
    h.answer("git", 0, "short");
    h.answer("git status", 3, "long");
    let r = h.call("git", &args(&["status", "-s"]));
    assert_eq!((r.status, r.stdout), (3, b"long".to_vec()));
    assert_eq!(h.call("git", &args(&["log"])).stdout, b"short");
    assert_eq!(h.call("ls", &[]).status, 0);
    assert_eq!(h.count("git "), 2);
}

#[test]
fn an_answer_holds_until_its_command_ran() {
    let h = Host::default();
    h.until("start", "probe", 1, "");
    assert_eq!(h.call("probe", &[]).status, 1);
    h.call("start", &[]);
    assert_eq!(h.call("probe", &[]).status, 0);
}

#[test]
fn a_containing_answer_goes_first() {
    let h = Host::default();
    h.answer("ssh", 0, "plain");
    h.answer_containing("secret", 2, "");
    assert_eq!(h.call("ssh", &args(&["host", "secret"])).status, 2);
}

#[test]
fn tee_then_cat_reads_the_file_back() {
    let h = Host::default();
    let r = h.call_input("ssh", &args(&["host", "tee", "/etc/x"]), b"body");
    assert!(r.ok());
    assert_eq!(h.file(Path::new("/etc/x")).unwrap(), b"body");
    assert_eq!(
        h.call("ssh", &args(&["host", "cat", "/etc/x"])).stdout,
        b"body"
    );
    assert_eq!(h.input_text("ssh host tee").unwrap(), "body");
}

#[test]
fn a_failed_tee_keeps_nothing() {
    let h = Host::default();
    h.answer("ssh host tee", 1, "");
    h.call_input("ssh", &args(&["host", "tee", "/etc/x"]), b"body");
    assert!(h.file(Path::new("/etc/x")).is_none());
}

#[test]
fn environment_and_bound_are_recorded() {
    let h = Host::default();
    h.call_env("git", &args(&["push"]), &[("K".into(), "v".into())]);
    h.call_within("df", &[], Duration::from_secs(5));
    assert_eq!(
        h.env_of("git push").unwrap(),
        vec![("K".into(), "v".into())]
    );
    assert_eq!(
        h.bounds.borrow()[0],
        ("df ".to_owned(), Duration::from_secs(5))
    );
}
