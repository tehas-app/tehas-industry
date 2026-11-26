//! A secret never reaches a command line: not a body put in a machine, not
//! a run's standard input. Both the typed calls and the lines they become
//! are walked, no record keeps more of it than its length, and its Debug
//! shows only that.

use std::time::Duration;

use provision::{
    FakeMachines, GuestCommand, IncusMachines, Machines, Presence, Replay, Run, Sample, Secret, Who,
};

use crate::machine_laws::{a, secret_file};

const TOKEN: &str = "not-a-real-secret-0123456789";

fn answering(argv: Vec<String>, stdin: &Secret) -> Sample {
    Sample {
        from: "written for the secrecy test".to_owned(),
        argv,
        stdin_len: Some(stdin.len()),
        status: Some(0),
        stdout: String::new(),
        stderr: String::new(),
        ms: 0,
        timeout: false,
        spawn: None,
    }
}

fn fed() -> Run {
    let mut run = Run::new(
        Who::Root,
        GuestCommand::new("sh", &["-c", "umask 077; cat > /etc/token"]).unwrap(),
        Duration::from_secs(25),
    );
    run.stdin = Some(Secret::new(TOKEN));
    run
}

#[test]
fn a_secret_reaches_no_line() {
    let body = Secret::new(TOKEN);
    let put: Vec<String> = [
        "incus",
        "exec",
        "a",
        "--",
        "sh",
        "-c",
        provision::PUT_SH,
        "put",
        "/home/tehas/.config/x",
        "tehas:tehas",
        "0600",
    ]
    .map(str::to_owned)
    .to_vec();
    let tee = [
        "incus",
        "exec",
        "a",
        "--",
        "sh",
        "-c",
        "umask 077; cat > /etc/token",
    ]
    .map(str::to_owned)
    .to_vec();
    let m = IncusMachines::new(Replay::new(&[answering(put, &body), answering(tee, &body)]));
    m.put(&a(), &secret_file(), &body).unwrap();
    m.exec(&a(), &fed()).unwrap();
    let asked = m.transport().asked();
    assert_eq!(asked.len(), 2);
    for (argv, len) in &asked {
        assert!(!argv.iter().any(|w| w.contains(TOKEN)), "{argv:?}");
        assert_eq!(*len, Some(TOKEN.len()), "only its length is kept");
    }
    assert!(m.transport().missed().is_empty());
}

#[test]
fn a_secret_reaches_no_call_of_the_fake() {
    let f = FakeMachines::new();
    f.machine(&a(), Presence::Running);
    f.put(&a(), &secret_file(), &Secret::new(TOKEN)).unwrap();
    f.exec(&a(), &fed()).unwrap();
    let calls = format!("{:?}", f.calls());
    assert!(!calls.contains(TOKEN), "{calls}");
}

#[test]
fn a_secret_shows_only_its_length() {
    let shown = format!("{:?}", fed());
    assert!(!shown.contains(TOKEN), "{shown}");
    assert!(
        shown.contains(&format!("Secret({} bytes)", TOKEN.len())),
        "{shown}"
    );
}
