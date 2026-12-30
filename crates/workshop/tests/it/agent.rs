//! `industry-workshop agent`, as the agent's unit runs it: on a socket of
//! its own, as the agent's user, with pi on the same stream (DS2 3.6).

use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use nix::errno::Errno;
use testing::{TestDir, unique_mark};

use super::program::{
    workshop, workshop_answered, workshop_fenced, workshop_seeing, workshop_unfenced,
};

/// A stand-in for pi: it says its arguments, its working folder and the
/// environment it was given, one a line, starts a sleeper that carries its
/// mark, then waits for its input to end.
const FAKE_PI: &str = r#"#!/usr/bin/env bash
for a in "$@"; do echo "arg $a"; done
echo "cwd $(pwd)"
env | sort | sed 's/^/env /'
ls -A "$TMPDIR" | sed 's/^/scratch /'
sleep 300 &
echo "sleeper $!"
echo "ready"
cat > /dev/null
"#;

struct Ground {
    _dir: TestDir,
    pi: PathBuf,
    home: PathBuf,
    scratch: PathBuf,
    keys: PathBuf,
    shared: PathBuf,
    memory: PathBuf,
    /// The folder of the records, which most of these tests have none of.
    records: PathBuf,
    /// What the unit gives the agent beside the folders.
    more: Vec<&'static str>,
}

fn ground(tag: &str) -> Ground {
    let dir = TestDir::new(&format!("agent-{tag}"));
    let at = |n: &str| dir.path().join(n);
    for d in [
        "home",
        "scratch",
        "keys",
        "shared/skills",
        "shared/extensions",
        "memory",
    ] {
        std::fs::create_dir_all(at(d)).unwrap();
    }
    let pi = at("pi");
    std::fs::write(&pi, FAKE_PI).unwrap();
    std::fs::set_permissions(&pi, std::fs::Permissions::from_mode(0o755)).unwrap();
    Ground {
        pi,
        home: at("home"),
        scratch: at("scratch"),
        keys: at("keys"),
        shared: at("shared"),
        memory: at("memory/memory.db"),
        records: PathBuf::from("/made-up/records"),
        more: Vec::new(),
        _dir: dir,
    }
}

/// The agent on one end of a socket pair, as its unit starts it, with no
/// new privileges to be had, no user namespace to be made and its network
/// fenced; the other end is the workshop's.
fn agent(g: &Ground) -> (Child, UnixStream) {
    started(g, workshop_fenced(&g.home), Stdio::inherit())
}

/// The agent started by `program`, with its standard error to `stderr`.
fn started(g: &Ground, program: Command, stderr: Stdio) -> (Child, UnixStream) {
    started_at(g, program, stderr, "192.0.2.1")
}

/// The same with the host's front at `front`.
fn started_at(g: &Ground, mut program: Command, stderr: Stdio, front: &str) -> (Child, UnixStream) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let input: OwnedFd = theirs.into();
    let output = input.try_clone().unwrap();
    let child = program
        .args(["agent", "--factory", "acme-web", "--pi"])
        .arg(&g.pi)
        .arg("--home")
        .arg(&g.home)
        .arg("--scratch")
        .arg(&g.scratch)
        .arg("--keys")
        .arg(&g.keys)
        .arg("--read-records")
        .arg(&g.records)
        .args(["--read-keys", "/made-up/read-keys"])
        .arg("--shared")
        .arg(&g.shared)
        .arg("--memory")
        .arg(&g.memory)
        .args(["--refused", front])
        .args(&g.more)
        .env_clear()
        .env("HOME", &g.home)
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .stdin(Stdio::from(input))
        .stdout(Stdio::from(output))
        .stderr(stderr)
        .spawn()
        .unwrap();
    (child, ours)
}

/// What the stand-in said up to its `ready` line.
fn said(stream: &mut UnixStream) -> Vec<String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut text = String::new();
    let mut byte = [0u8; 1];
    while !text.ends_with("ready\n") {
        match stream.read(&mut byte) {
            Ok(1) => text.push(byte[0] as char),
            _ => break,
        }
    }
    text.lines().map(str::to_owned).collect()
}

fn waited(child: &mut Child, within: Duration) -> Option<std::process::ExitStatus> {
    let end = Instant::now() + within;
    while Instant::now() < end {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    None
}

fn gone(pid: u32) -> bool {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    status.is_empty() || status.contains("State:\tZ")
}

/// The agent reads its one line and starts pi on its stream: pi's model
/// from the line, the listed names from the line, and its home, its
/// scratch, its rules, its settings and its key the agent's own, under the
/// folders the unit named, with the skills and extensions the workshop
/// keeps linked in. The scratch is emptied first. When the
/// workshop's end of the stream closes, pi ends, and what it left running
/// is ended with it.
#[test]
fn the_agent_starts_pi_on_its_stream_in_its_own_folders() {
    let g = ground("starts");
    std::fs::create_dir_all(g.scratch.join("acme-web")).unwrap();
    std::fs::write(g.scratch.join("acme-web").join("left"), "x").unwrap();
    // The agent ends every process that carries its mark, so a mark that another
    // run of this test has too would end that run's pi.
    let mark = unique_mark("agent");
    let (mut child, mut stream) = agent(&g);
    let line = format!(
        "{{\"model\":\"example-model\",\"env\":{{\"MW_FACTORY\":\"acme-web\",\
         \"MW_REPO\":\"acme/web\",\"INDUSTRY_WORKSHOP_PI\":\"{mark}\"}}}}\n"
    );
    stream.write_all(line.as_bytes()).unwrap();
    let lines = said(&mut stream);
    let has = |l: &str| lines.iter().any(|x| x == l);
    let at = |p: &Path| p.display().to_string();
    let system = g.home.join("system.md");
    for line in [
        "arg --mode".to_owned(),
        "arg rpc".to_owned(),
        "arg --no-session".to_owned(),
        "arg --append-system-prompt".to_owned(),
        format!("arg {}", at(&system)),
        "arg --model".to_owned(),
        "arg example-model".to_owned(),
        format!("cwd {}", at(&g.home)),
        format!("env HOME={}", at(&g.home)),
        format!("env TMPDIR={}", at(&g.scratch.join("acme-web"))),
        format!(
            "env MW_MCP_KEY_FILE={}",
            at(&g.keys.join("INDUSTRY_MCP_KEY_ACME_WEB"))
        ),
        "env MW_READ_RECORDS=/made-up/records".to_owned(),
        "env MW_READ_KEYS=/made-up/read-keys".to_owned(),
        format!("env MW_MEMORY={}", at(&g.memory)),
        "env MW_FACTORY=acme-web".to_owned(),
        "env MW_REPO=acme/web".to_owned(),
        format!("env INDUSTRY_WORKSHOP_PI={mark}"),
    ] {
        assert!(has(&line), "{line}: {lines:#?}");
    }
    assert!(
        !lines.iter().any(|l| l.starts_with("scratch ")),
        "the scratch was not emptied: {lines:#?}"
    );
    let system_text = std::fs::read_to_string(&system).unwrap();
    assert_eq!(system_text, workshop_sessions::SYSTEM);
    let settings = std::fs::read_to_string(g.home.join(".pi/agent/settings.json")).unwrap();
    assert!(settings.contains("shellPath"), "{settings}");
    for name in ["skills", "extensions"] {
        assert_eq!(
            std::fs::read_link(g.home.join(".pi/agent").join(name)).unwrap(),
            g.shared.join(name)
        );
    }
    let sleeper: u32 = lines
        .iter()
        .find_map(|l| l.strip_prefix("sleeper "))
        .and_then(|p| p.parse().ok())
        .expect("the sleeper's pid");
    drop(stream);
    let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
    assert!(status.success(), "{status}");
    let end = Instant::now() + Duration::from_secs(10);
    while !gone(sleeper) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(gone(sleeper), "what pi left running still runs");
}

/// A line the agent does not read starts no pi: the agent says why and
/// ends with 64, and nothing was run.
#[test]
fn a_line_the_agent_does_not_read_starts_no_pi() {
    let g = ground("refuses");
    for line in [
        "{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-web\",\"LD_PRELOAD\":\"/x\"}}\n",
        "not json\n",
        "",
    ] {
        let (mut child, mut stream) = agent(&g);
        stream.write_all(line.as_bytes()).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let lines = said(&mut stream);
        let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
        assert_eq!(status.code(), Some(64), "{line:?}");
        assert!(lines.is_empty(), "{line:?}: {lines:#?}");
    }
}

/// A session is of the factory its unit names: a line for another starts no
/// pi, and the agent ends with 64.
#[test]
fn a_line_for_another_factory_starts_no_pi() {
    let g = ground("another");
    std::fs::write(&g.pi, MARKING_PI).unwrap();
    let (mut child, mut stream) = started(&g, workshop_fenced(&g.home), Stdio::piped());
    stream
        .write_all(b"{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-api\"}}\n")
        .unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let lines = said(&mut stream);
    let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
    let why = errors(&mut child);
    assert_eq!(status.code(), Some(64), "{why}");
    assert!(!g.home.join("pi-started").exists(), "pi was started: {why}");
    assert!(lines.is_empty(), "{lines:#?}");
    assert!(
        why.contains("acme-web") && why.contains("acme-api"),
        "{why}"
    );
}

/// Where a session would see the processes of other users, or cannot tell, the
/// agent says so and ends with a number of its own, before it was sent a byte:
/// pi is not started, no folder is touched and the key is not read. The chat
/// and the journal have one line each, with what a person does. This machine
/// shows them, and nothing around the agent talks it out of the look: no
/// variable of its environment, and no flag.
#[test]
fn an_agent_that_sees_other_users_processes_starts_nothing() {
    let first = first_process();
    let cannot_tell = [Errno::EACCES, Errno::EIO].map(|e| vec![("openat", e as i32)]);
    let answers = std::iter::once(Vec::new()).chain(cannot_tell);
    for answers in answers {
        let g = ground("sees");
        std::fs::write(&g.pi, MARKING_PI).unwrap();
        std::fs::create_dir_all(g.scratch.join("acme-web")).unwrap();
        std::fs::write(g.scratch.join("acme-web/left"), "x").unwrap();
        // One that cannot be read: an agent that opened it would say so.
        std::fs::create_dir(g.keys.join("INDUSTRY_MCP_KEY_ACME_WEB")).unwrap();
        let mut program = Command::new("env");
        let seeing = workshop_seeing(
            &g.home,
            &[&[("sendto", Errno::EPERM as i32)], &answers[..]].concat(),
        );
        // `env` stands between, since the test clears what is set before it.
        for name in [
            "PROC",
            "PROC_ROOT",
            "INDUSTRY_PROC",
            "INDUSTRY_WORKSHOP_PROC",
            "PROTECT_PROC",
        ] {
            program.arg(format!("{name}=/nowhere"));
        }
        program.arg(seeing.get_program()).args(seeing.get_args());
        let (mut child, mut stream) = started(&g, program, Stdio::piped());
        let mut told = String::new();
        let mut byte = [0u8; 1];
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        while !told.ends_with('\n') {
            assert_eq!(stream.read(&mut byte).unwrap(), 1, "{told}");
            told.push(byte[0] as char);
        }
        // Whoever asks can still write its line, and loses no word by it.
        stream
            .write_all(b"{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-web\"}}\n")
            .unwrap();
        assert!(said(&mut stream).is_empty(), "more than one line");
        let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
        let why = errors(&mut child);
        assert_eq!(status.code(), Some(77), "{first}: {why}");
        let left = std::fs::read_dir(&g.home).unwrap().count();
        assert_eq!(left, 0, "the home was touched, or pi was started: {why}");
        assert!(g.scratch.join("acme-web/left").exists(), "{why}");
        let told: serde_json::Value = serde_json::from_str(&told).expect("one line of JSON");
        let told = told["industry-workshop"].as_str().unwrap();
        for word in [
            "ProtectProc=",
            "sudo industry workshop create",
            "systemd 247",
        ] {
            assert!(told.contains(word), "{word}: {told}");
        }
        assert_eq!(why.lines().count(), 1, "{why}");
        assert!(why.trim_end().ends_with(told), "{why}");
    }
    let mut g = ground("flag");
    for flag in ["--proc", "--no-look", "--look"] {
        g.more = vec![flag, "/nowhere"];
        let (mut child, _stream) = started(&g, workshop_fenced(&g.home), Stdio::null());
        let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
        assert_eq!(status.code(), Some(64), "{flag}");
    }
}

/// The look alone, asked on the agent's socket as the doctor asks it: 0 where
/// others are hidden from the agent, 77 with its words where they are not, and
/// 75 where no agent answers, one that ended before the look among them. pi is
/// started by none.
#[test]
fn the_look_is_asked_of_the_agent_on_its_socket() {
    let first = first_process();
    let g = ground("look");
    std::fs::write(&g.pi, MARKING_PI).unwrap();
    let at = g.home.with_file_name("agent.sock");
    let asked = || {
        let mut c = workshop(&g.home);
        let out = c.args(["look", "--socket"]).arg(&at).output().unwrap();
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    };
    let (code, _, why) = asked();
    assert_eq!(code, Some(75), "no socket: {why}");

    let listens = std::os::unix::net::UnixListener::bind(&at).unwrap();
    for (program, ends, agent_ends) in [
        (workshop_fenced(&g.home), 0, 0),
        (workshop_seeing(&g.home, &[]), 77, 77),
        (workshop(&g.home), 75, 78),
    ] {
        let mut program = program;
        let (code, out, why) = std::thread::scope(|threads| {
            let asked = threads.spawn(asked);
            let input: OwnedFd = listens.accept().unwrap().0.into();
            let output = input.try_clone().unwrap();
            program
                .args(["agent", "--factory", "acme-web", "--pi"])
                .arg(&g.pi);
            for (flag, folder) in [
                ("--home", &g.home),
                ("--scratch", &g.scratch),
                ("--keys", &g.keys),
                ("--read-records", &g.keys),
                ("--read-keys", &g.keys),
                ("--shared", &g.shared),
                ("--memory", &g.memory),
            ] {
                program.arg(flag).arg(folder);
            }
            let mut agent = program.stdin(input).stdout(output).spawn().unwrap();
            // Its own ends of the stream go with it.
            drop(program);
            let status = waited(&mut agent, Duration::from_secs(30)).expect("the agent ended");
            assert_eq!(status.code(), Some(agent_ends), "{first}");
            asked.join().unwrap()
        });
        assert_eq!(code, Some(ends), "{first}: {out}{why}");
        assert_eq!(
            out.contains("sudo industry workshop create"),
            ends == 77,
            "{out}"
        );
        assert!(!g.home.join("pi-started").exists());
    }
    for args in [&[][..], &["--socket"], &["--socket", ""], &["/a"]] {
        let status = workshop(&g.home)
            .arg("look")
            .args(args)
            .output()
            .unwrap()
            .status;
        assert_eq!(status.code(), Some(64), "{args:?}");
    }
}

/// Whose the first process of this machine is, and who runs the test, for a law
/// that needs the first to be there.
fn first_process() -> String {
    use std::os::unix::fs::MetadataExt as _;
    let first = std::fs::metadata("/proc/1").expect("this law needs a visible /proc/1");
    let me = nix::unistd::geteuid();
    format!("/proc/1 is of user {}, the test of user {me}", first.uid())
}

/// All that the agent wrote for the journal.
fn errors(child: &mut Child) -> String {
    let mut why = String::new();
    let mut stderr = child.stderr.take().unwrap();
    stderr.read_to_string(&mut why).unwrap();
    why
}

/// A stand-in for pi that leaves a mark in its home when it starts.
const MARKING_PI: &str = r#"#!/usr/bin/env bash
touch "$HOME/pi-started"
echo "ready"
cat > /dev/null
"#;

/// The fence around pi is read from the agent's own running process, not
/// from its unit's text (DS2 3.5): a unit that is up proves nothing, and a
/// drop-in of an image's may undo `NoNewPrivileges`. Started with new
/// privileges to be had, the agent says which fence is missing, ends with
/// 78 and starts no pi; the same program as the unit fences it starts it.
#[test]
fn an_agent_with_new_privileges_fails_the_check() {
    let own = std::fs::read_to_string("/proc/self/status").unwrap();
    assert!(
        own.lines().any(|l| l == "NoNewPrivs:\t0"),
        "this law needs a test run that may still gain privileges: {own}"
    );
    let line = "{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-web\"}}\n";
    let g = ground("unfenced");
    std::fs::write(&g.pi, MARKING_PI).unwrap();
    let mark = g.home.join("pi-started");
    let (mut child, mut stream) = started(&g, workshop(&g.home), Stdio::piped());
    // The agent may end before it reads a byte: the line can find no reader.
    let _ = stream.write_all(line.as_bytes());
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let lines = said(&mut stream);
    let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
    let mut why = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut why)
        .unwrap();
    assert_eq!(status.code(), Some(78), "{why}");
    assert!(lines.is_empty(), "{lines:#?}");
    assert!(!mark.exists(), "pi was started: {why}");
    assert!(why.contains("NoNewPrivs"), "which fence: {why}");
    assert_eq!(why.lines().count(), 1, "{why}");

    let (mut child, mut stream) = agent(&g);
    stream.write_all(line.as_bytes()).unwrap();
    let lines = said(&mut stream);
    assert!(lines.iter().any(|l| l == "ready"), "{lines:#?}");
    assert!(mark.exists(), "pi was not started");
    drop(stream);
    let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
    assert!(status.success(), "{status}");
}

/// A program that can make a user namespace holds every capability inside it.
/// The agent asks its own process, not its unit's text: where one can be made
/// it says which fence is missing, in the journal and in the one line the
/// session shows in the chat, ends with 78 and starts no pi
/// (tehas-app/tehas-industry#3151). That pi starts where none can be made,
/// each law with a started pi says.
///
/// It asks before the network's fence, which is open here, and before it has a
/// thread, for a process with threads can make no user namespace: a thread
/// would be refused here, and the agent would fail with other words.
#[test]
fn an_agent_that_can_make_a_user_namespace_starts_no_pi() {
    let line = "{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-web\"}}\n";
    let no = Errno::EPERM as i32;
    // One was made; no room for one, which a changed limit gives back.
    for errno in [0, Errno::ENOSPC as i32] {
        let g = ground("namespaces");
        std::fs::write(&g.pi, MARKING_PI).unwrap();
        let answers = [("unshare", errno), ("clone", no), ("clone3", no)];
        let program = workshop_answered(&g.home, &answers);
        let (mut child, mut stream) = started(&g, program, Stdio::piped());
        stream.write_all(line.as_bytes()).unwrap();
        let lines = said(&mut stream);
        let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
        let mut why = String::new();
        let mut stderr = child.stderr.take().unwrap();
        stderr.read_to_string(&mut why).unwrap();
        assert!(!g.home.join("pi-started").exists(), "pi was started: {why}");
        assert_eq!(status.code(), Some(78), "{why}");
        assert_eq!(why.lines().count(), 1, "{why}");
        assert_eq!(lines.len(), 1, "{lines:#?}");
        let told: serde_json::Value = serde_json::from_str(&lines[0]).expect("one line of JSON");
        let told = told["industry-workshop"].as_str().unwrap();
        assert!(told.contains("RestrictNamespaces"), "which fence: {told}");
        assert!(
            told.contains("systemctl cat industry-agent-96de3724@.service"),
            "{told}"
        );
        assert!(why.trim_end().ends_with(told), "{why}");
    }
}

/// Where the container's network fence is not there the agent starts no pi:
/// it says so on its stream, in the one line the session shows in the chat,
/// with the command that brings the fence, and ends with 78.
#[test]
fn an_agent_without_its_network_fence_says_so_and_starts_no_pi() {
    let line = "{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-web\"}}\n";
    let g = ground("open");
    std::fs::write(&g.pi, MARKING_PI).unwrap();
    let (mut child, mut stream) = started(&g, workshop_unfenced(&g.home), Stdio::piped());
    stream.write_all(line.as_bytes()).unwrap();
    let lines = said(&mut stream);
    let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
    assert_eq!(status.code(), Some(78));
    assert!(!g.home.join("pi-started").exists(), "pi was started");
    assert_eq!(lines.len(), 1, "{lines:#?}");
    let told: serde_json::Value = serde_json::from_str(&lines[0]).expect("one line of JSON");
    let why = told["industry-workshop"].as_str().unwrap();
    assert!(why.contains("network fence"), "{why}");
    assert!(why.contains("sudo industry workshop create"), "{why}");
}

/// Where the fence cannot be asked, as the container has no network, no pi
/// starts either, and the chat reads that and not that the fence is missing.
#[test]
fn an_agent_that_cannot_ask_its_fence_starts_no_pi() {
    let line = "{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-web\"}}\n";
    let g = ground("cut");
    std::fs::write(&g.pi, MARKING_PI).unwrap();
    let cut = workshop_answered(&g.home, &[("sendto", Errno::ENETUNREACH as i32)]);
    let (mut child, mut stream) = started(&g, cut, Stdio::piped());
    stream.write_all(line.as_bytes()).unwrap();
    let lines = said(&mut stream);
    let status = waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
    assert_eq!(status.code(), Some(78));
    assert!(!g.home.join("pi-started").exists(), "pi was started");
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("has no network"), "{lines:#?}");
}

/// Where the factory's records are not at the host's front, the fence keeps
/// pi from them: the agent says so on the stream, once and first, and pi
/// starts. Records at the front are no line.
#[test]
fn an_agent_whose_records_are_elsewhere_says_so_and_starts_pi() {
    for (url, shut) in [
        ("https://acme-web.example.org/mcp", true),
        ("http://192.0.2.9/mcp", true),
        ("http://192.0.2.1/mcp", true),
        // A name to the program, and 127.0.0.1 to every resolver; localhost is ::1
        // on some machines.
        ("http://127.1/mcp", false),
    ] {
        let line = format!(
            "{{\"model\":\"m\",\"env\":{{\"MW_FACTORY\":\"acme-web\",\"MW_MCP_URL\":\"{url}\"}}}}\n"
        );
        let g = ground("elsewhere");
        std::fs::write(&g.pi, MARKING_PI).unwrap();
        let front = if shut { "192.0.2.1" } else { "127.0.0.1" };
        let fenced = workshop_fenced(&g.home);
        let (mut child, mut stream) = started_at(&g, fenced, Stdio::piped(), front);
        stream.write_all(line.as_bytes()).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let lines = said(&mut stream);
        waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
        assert!(g.home.join("pi-started").exists(), "pi was not started");
        let told = lines.iter().filter(|l| l.contains("industry-workshop"));
        assert_eq!(told.count(), usize::from(shut), "{url}: {lines:#?}");
        if shut {
            let told: serde_json::Value = serde_json::from_str(&lines[0]).expect("its line first");
            let why = told["industry-workshop"].as_str().unwrap();
            assert!(why.contains("does not read the factory's records"), "{why}");
        }
    }
}

/// A factory that is read over HTTPS is read by the host's forwarder, wherever its MCP
/// server is: the agent says nothing of that one. Once it is read by MCP again, it does.
#[test]
fn an_agent_whose_factory_is_read_over_https_says_nothing_of_its_mcp_server() {
    let reads = super::support::Reads::over_mcp("acme-web");
    let fake = testing::FakeRead::start(testing::ReadScript::default());
    let told = |tag: &str| {
        let mut g = ground(tag);
        g.records = reads.records();
        std::fs::write(&g.pi, MARKING_PI).unwrap();
        let line = "{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-web\",\
                    \"MW_MCP_URL\":\"https://acme-web.example.org/mcp\"}}\n";
        let (mut child, mut stream) = started(&g, workshop_fenced(&g.home), Stdio::piped());
        stream.write_all(line.as_bytes()).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let lines = said(&mut stream);
        waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
        assert!(
            g.home.join("pi-started").exists(),
            "{tag}: pi was not started"
        );
        let shut = "does not read the factory's records";
        lines.iter().filter(|l| l.contains(shut)).count()
    };
    assert_eq!(told("by-mcp"), 1);
    reads.go_over_https("acme-web", &fake);
    assert_eq!(told("over-https"), 0);
    reads.go_back_to_mcp("acme-web");
    assert_eq!(told("mcp-again"), 1);
}

/// A repository of the factory's that has no socket for this session: the
/// agent names each on the stream, first, and pi starts.
#[test]
fn an_agent_names_the_repositories_it_does_not_reach_and_starts_pi() {
    let line = "{\"model\":\"m\",\"env\":{\"MW_FACTORY\":\"acme-web\"}}\n";
    let mut g = ground("unreached");
    g.more = vec!["--unreached", "acme/backlog", "--unreached", "acme/parts"];
    std::fs::write(&g.pi, MARKING_PI).unwrap();
    let (mut child, mut stream) = started(&g, workshop_fenced(&g.home), Stdio::piped());
    stream.write_all(line.as_bytes()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let lines = said(&mut stream);
    waited(&mut child, Duration::from_secs(30)).expect("the agent ended");
    assert!(g.home.join("pi-started").exists(), "pi was not started");
    for (line, repository) in lines.iter().zip(["acme/backlog", "acme/parts"]) {
        let told: serde_json::Value = serde_json::from_str(line).expect("its lines first");
        let why = told["industry-workshop"].as_str().unwrap();
        assert!(
            why.contains(&format!("does not reach {repository}:")),
            "{why}"
        );
    }
}

/// The fence asked by itself, as `create`, the doctor and an adapter host's
/// unit ask it: 0 where it holds, 78 with the command that brings it where
/// it does not, and 75 where it was not asked. A socket that cannot be made
/// asks nothing, though its error is the one of a refused packet.
#[test]
fn the_fence_is_asked_by_a_verb_of_its_own() {
    let g = ground("verb");
    let asked = |mut c: Command, args: &[&str]| {
        let out = c.arg("fence").args(args).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), said)
    };
    let refused = ["--refused", "192.0.2.1"];
    assert_eq!(
        asked(workshop_fenced(&g.home), &refused),
        (Some(0), String::new())
    );
    let (code, said) = asked(workshop_unfenced(&g.home), &refused);
    assert_eq!(code, Some(78), "{said}");
    assert!(said.contains("sudo industry workshop create"), "{said}");
    for (call, errno) in [("sendto", Errno::ENETUNREACH), ("bind", Errno::EPERM)] {
        let (code, said) = asked(
            workshop_answered(&g.home, &[(call, errno as i32)]),
            &refused,
        );
        assert_eq!(code, Some(75), "{call}: {said}");
        assert!(said.contains("cannot be asked"), "{said}");
    }
    for args in [&[][..], &["--refused"], &["--refused", "a.name"]] {
        let (code, _) = asked(workshop_fenced(&g.home), args);
        assert_eq!(code, Some(64), "{args:?}");
    }
}

/// A stand-in for pi that runs the millwright skill's own scripts, as pi
/// runs them, from the skills folder the agent linked into its home, and
/// says how each ended and what it said.
const SCRIPTS_PI: &str = r#"#!/usr/bin/env bash
s=$HOME/.pi/agent/skills/millwright/scripts
for verb in "mw-mem hold free 21" "queue" "file-issue search map" "approvals" "pseudonym acme"; do
  set -- $verb
  out=$("$s/$1" "${@:2}" 2>&1)
  echo "rc $1 $?"
  printf '%s\n' "$out" | sed "s/^/said $1 /"
done
echo "ready"
cat > /dev/null
"#;

/// A stand-in for a program a script ends in: it writes down its words and
/// the settings it was handed, under `log`, and exits 0.
fn recorder(log: &Path) -> String {
    format!(
        "#!/usr/bin/env bash\n\
         {{ echo \"ran $(basename \"$0\") $*\"; env | grep -E '^(MW_|HOME=)' | sort; }} \
         > '{}/'\"$(basename \"$0\").$1\"\n",
        log.display()
    )
}

/// The millwright skill's scripts run as the agent's sessions run them:
/// started by pi, which the agent started with its own home, its own key
/// and its own memory, in the agent's layout, with the settings file
/// `industry workshop create` writes for the agent and the factory's
/// settings where the agent's unit shows them. None stops with 78, each
/// reaches its program with the agent's settings, and the memory they name
/// is the one a hold is kept in: a hold recorded there holds the issue.
#[test]
fn the_skill_scripts_run_as_the_agent_in_its_layout() {
    let g = ground("scripts");
    std::fs::write(&g.pi, SCRIPTS_PI).unwrap();
    let root = g.home.parent().unwrap().to_path_buf();
    let (settings, log, bin) = (root.join("settings"), root.join("log"), root.join("bin"));
    for d in [settings.join("acme-web"), log.clone(), bin.clone()] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(
        settings.join("acme-web/millwright.env"),
        "MW_INDUSTRY=i1\nMW_FACTORY=acme-web\nMW_ADAPTER=tehas\nMW_REPO=acme/web\n\
         MW_RESERVED=\nMW_BACKLOG=acme/backlog\nMW_COMPONENTS=\"web=acme/web\"\n",
    )
    .unwrap();
    std::fs::write(g.keys.join("INDUSTRY_MCP_KEY_ACME_WEB"), "key\n").unwrap();
    let conf = g.home.join(".config/millwright");
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::write(
        conf.join("acme-web.env"),
        service_containers::workshop::agent_factory_env(
            "acme-web",
            &settings.display().to_string(),
            &g.keys.display().to_string(),
            &g.keys.display().to_string(),
        ),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright"),
        g.shared.join("skills/millwright"),
    )
    .unwrap();
    for program in ["industry-millwright", "industry-workshop"] {
        let at = bin.join(program);
        std::fs::write(&at, recorder(&log)).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // A hold kept in the agent's memory before the session starts.
    let given = |k: &str| match k {
        "MW_INDUSTRY" => Some("i1".to_owned()),
        "MW_FACTORY" => Some("acme-web".to_owned()),
        "MW_REPO" => Some("acme/web".to_owned()),
        "MW_MEMORY" => Some(g.memory.display().to_string()),
        _ => None,
    };
    let mem = |get: &dyn Fn(&str) -> Option<String>, args: &[&str]| {
        let s = millwright::mem::Settings::read(get).expect("the memory's settings");
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        millwright::mem::run(&args, &s, &NoReads, &mut std::io::sink())
    };
    mem(
        &given,
        &["hold", "add", "issues:21", "alice", "alice says", "not yet"],
    )
    .expect("the hold is kept");

    let (mut child, mut stream) = agent(&g);
    let path = format!("{}:/usr/bin:/bin", bin.display());
    stream
        .write_all(
            format!(
                "{{\"model\":\"m\",\"env\":{{\"MW_FACTORY\":\"acme-web\",\"MW_REACH\":\"mcp\",\
                 \"MW_REPO\":\"acme/web\",\"PATH\":\"{path}\"}}}}\n"
            )
            .as_bytes(),
        )
        .unwrap();
    let lines = said(&mut stream);
    drop(stream);
    let _ = waited(&mut child, Duration::from_secs(30));
    for script in ["mw-mem", "queue", "file-issue", "approvals", "pseudonym"] {
        let rc = format!("rc {script} 0");
        assert!(lines.contains(&rc), "{rc}: {lines:#?}");
    }
    let read = |program: &str| std::fs::read_to_string(log.join(program)).unwrap_or_default();
    let mw = read("industry-millwright.mem");
    let filed = read("industry-millwright.file-issue");
    let queue = read("industry-workshop.queue");
    assert!(
        mw.starts_with("ran industry-millwright mem hold free 21\n"),
        "{mw}"
    );
    assert!(
        filed.starts_with("ran industry-millwright file-issue search map\n"),
        "{filed}"
    );
    assert!(
        queue.starts_with("ran industry-workshop queue acme-web\n"),
        "{queue}"
    );
    let at = |p: &Path| p.display().to_string();
    for (name, want) in [
        ("MW_INDUSTRY", "i1".to_owned()),
        ("MW_MEMORY", at(&g.memory)),
        ("MW_SETTINGS_DIR", at(&settings.join("acme-web"))),
        (
            "MW_MCP_KEY_FILE",
            at(&g.keys.join("INDUSTRY_MCP_KEY_ACME_WEB")),
        ),
        ("HOME", at(&g.home)),
    ] {
        for (program, text) in [("mw-mem", &mw), ("file-issue", &filed), ("queue", &queue)] {
            let line = format!("\n{name}={want}\n");
            assert!(text.contains(&line), "{program}: {name}: {text}");
        }
    }
    // The agent holds no gate: its settings leave it empty.
    assert!(
        !mw.lines()
            .any(|l| l.starts_with("MW_GATE=") && l != "MW_GATE="),
        "{mw}"
    );
    // mw-mem's own verb, with what the script handed it, finds the hold.
    let handed = |k: &str| {
        mw.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(n, _)| *n == k)
            .map(|(_, v)| v.to_owned())
    };
    let held = mem(&handed, &["hold", "free", "21"]).expect_err("the issue is held");
    assert_eq!(held.code, 2, "{}", held.why);
    // The approvals' records sit beside the agent's memory, and the
    // pseudonyms' table and salt under its home, with no setting moving
    // either: the places `industry workshop create` carries 2.1's to.
    let approvals = read("industry-millwright.approvals");
    let record = g.memory.parent().unwrap().join("approvals/i1/acme-web");
    assert!(
        approvals.starts_with(&format!(
            "ran industry-millwright approvals --repo acme/web --record {}\n",
            record.display()
        )),
        "{approvals}"
    );
    let named = read("industry-millwright.pseudonym");
    assert!(
        named.starts_with("ran industry-millwright pseudonym acme\n"),
        "{named}"
    );
    assert!(
        named.contains(&format!("\nHOME={}\n", at(&g.home))),
        "{named}"
    );
    assert!(
        !named
            .lines()
            .any(|l| l.starts_with("MW_CONFIG_DIR=") || l.starts_with("MW_PSEUDONYMS=")),
        "{named}"
    );
    assert_eq!(
        Path::new(service_containers::workshop::AGENT_MEMORY).parent(),
        Some(Path::new(service_containers::workshop::AGENT_MEMORY_DIR))
    );
    assert_eq!(
        service_containers::workshop::AGENT_CONFIG,
        format!(
            "{}/.config/millwright",
            service_containers::workshop::AGENT_HOME
        )
    );
    assert_eq!(
        service_containers::workshop::AGENT_DATA,
        format!(
            "{}/.local/share/millwright",
            service_containers::workshop::AGENT_HOME
        )
    );
}

/// The memory's verbs read no issue here.
struct NoReads;

impl millwright::mem::Subjects for NoReads {
    fn subjects(&self, _repo: &str, _numbers: &[u64]) -> millwright::mem::Read {
        Default::default()
    }
}
