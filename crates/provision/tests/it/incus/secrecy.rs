//! A secret never reaches a command line: not a body put in a machine, not
//! a run's standard input. Both the typed calls and the lines they become
//! are walked, no record keeps more of it than its length, and its Debug
//! shows none of it.

use std::time::Duration;

use provision::{
    FakeMachines, GuestCommand, GuestPath, IncusMachines, Machines, Mode, Owner, Presence, PutFile,
    Replay, Run, Sample, Secret, Service, Target, UserName, Who,
};

use crate::machine_laws::{a, secret_file};

const TOKEN: &str = "not-a-real-secret-0123456789";

fn answering(argv: Vec<String>, stdin: &Secret) -> Sample {
    Sample {
        from: "written for the secrecy test".to_owned(),
        argv,
        stdin_len: Some(stdin.expose().len()),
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
        "--cwd",
        "/",
        "--",
        "/usr/sbin/runuser",
        "-u",
        "tehas",
        "--",
        "sh",
        "-c",
        provision::PUT_AS_USER_SH,
        "put",
        "/home/tehas/.config/x",
        "0600",
        &TOKEN.len().to_string(),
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
fn a_secret_shows_none_of_itself() {
    let shown = format!("{:?}", fed());
    assert!(!shown.contains(TOKEN), "{shown}");
    assert!(shown.contains("Secret(..)"), "{shown}");
}

/// Every sample of redact's corpus, fed to a run, prints as `Secret(..)`
/// (G10, N8-3).
#[test]
fn a_run_fed_any_sample_prints_none_of_it() {
    for s in redact::secret_samples() {
        let mut run = fed();
        run.stdin = Some(Secret::new(s.value.clone()));
        let shown = format!("{run:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(shown.contains("Secret(..)"), "{shown}");
        assert_eq!(
            run.stdin.as_ref().map(|s| s.expose().len()),
            Some(s.value.len())
        );
    }
}

/// A file root's and read through a group, as Obeya's secrets are: the adapter writes `root:<group>` and the mode, and the
/// body goes on standard input alone.
#[test]
fn a_file_read_through_a_group_is_put_root_s_and_its_body_on_stdin() {
    let path = "/etc/tehas-obeya/key.env";
    // The length is one of bytes: the first letter here has two.
    let body = Secret::new(format!("# \u{e9}\nINDUSTRY_ANNEX_OBEYA_KEY={TOKEN}\n"));
    let argv: Vec<String> = [
        "incus",
        "exec",
        "obeya",
        "--",
        "sh",
        "-c",
        provision::PUT_SH,
        "put",
        path,
        "root:obeya",
        "0640",
        &body.expose().len().to_string(),
    ]
    .map(str::to_owned)
    .to_vec();
    let m = IncusMachines::new(Replay::new(&[answering(argv.clone(), &body)]));
    let to = PutFile {
        alone: false,
        path: GuestPath::new(path).unwrap(),
        owner: Owner::Group(UserName::new("obeya").unwrap()),
        mode: Mode::new(0o640).unwrap(),
    };
    m.put(&Target::Service(Service::Obeya), &to, &body).unwrap();
    assert!(
        m.transport().missed().is_empty(),
        "{:?}",
        m.transport().missed()
    );
    let asked = m.transport().asked();
    assert_eq!(
        asked,
        [(argv, Some(body.expose().len()))],
        "the line whole, and the input's length alone"
    );
    assert!(!asked[0].0.iter().any(|w| w.contains(TOKEN)));
}
