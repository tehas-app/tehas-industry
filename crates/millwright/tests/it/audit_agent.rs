//! `industry-millwright audit-agent`: an audit's agent runs in a sandbox in
//! which no credential of the pass that started it can be reached, so it
//! cannot write to the component it audits (#1159).
//!
//! The tests that start an agent need bwrap and user namespaces. Where the
//! machine has neither they check that the verb refuses with 78, then say
//! loudly that the rest was skipped; `MW_REQUIRE_SANDBOX=1` makes that a
//! failure, for a runner that must have the sandbox.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use millwright::{
    AuditAgentKind, Kept, Layout, audit_agent_refused, bwrap_args, credential_in, forbidden,
    passed_names, probe, probe_at,
};
use testing::TestDir;

const BIN: &str = env!("CARGO_BIN_EXE_industry-millwright");

/// Values the parent holds that must not reach the agent.
const SECRETS: [&str; 8] = [
    "ghs_parenttoken0123456789",
    "github_pat_parent0123456789",
    "/run/parent-gh-config",
    "/run/parent-ssh-agent.sock",
    "gho_hostsyml0123456789",
    "-----BEGIN OPENSSH PRIVATE KEY----- parentkey",
    "mcp-secret-0123456789",
    "harness-token-0123456789",
];

/// Whether this machine can make the sandbox. When it cannot, the verb must
/// refuse with 78 naming the fix, and the caller skips the rest, saying so
/// past the test harness's capture.
fn sandbox_or_skip(test: &str, refusal: impl FnOnce() -> Output) -> bool {
    let Err(why) = probe() else {
        return true;
    };
    let out = refusal();
    assert_eq!(out.status.code(), Some(78), "no sandbox, no agent: {out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("bubblewrap"),
        "the refusal names the fix: {out:?}"
    );
    assert!(
        std::env::var("MW_REQUIRE_SANDBOX").as_deref() != Ok("1"),
        "MW_REQUIRE_SANDBOX=1 and this machine has no audit sandbox: {why}"
    );
    let _ = writeln!(
        std::io::stderr().lock(),
        "\n*** SKIPPED {test}: this machine cannot make the audit's sandbox, so the agent was not \
         started and what it can reach was not checked. The refusal (78) was. {why} ***\n"
    );
    false
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn refs(repo: &Path) -> String {
    let out = Command::new("git")
        .args(["for-each-ref", "--format=%(refname)"])
        .current_dir(repo)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A bare repository standing for the forge, and the audit's clone of it
/// with one commit pushed. A second forge lies inside the clone, where the
/// agent can see it, so a push to it fails only because of the sandbox's
/// git configuration.
fn clone_of_origin(dir: &TestDir) -> (PathBuf, PathBuf) {
    let origin = dir.join("origin.git");
    let clone = dir.join("clone");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare"]);
    git(dir, &["clone", "-q", origin.to_str().unwrap(), "clone"]);
    std::fs::write(clone.join("README"), "a component\n").unwrap();
    git(&clone, &["add", "README"]);
    git(&clone, &["commit", "-q", "-m", "one"]);
    git(&clone, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let near = clone.join("near.git");
    std::fs::create_dir_all(&near).unwrap();
    git(&near, &["init", "-q", "--bare"]);
    git(&clone, &["remote", "add", "near", near.to_str().unwrap()]);
    (origin, clone)
}

/// The pass's home: a gh login, SSH keys, the millwright's settings and a
/// secrets folder with the factory's MCP key.
fn pass_home(dir: &TestDir) -> PathBuf {
    let home = dir.join("home");
    for (path, text) in [
        (
            ".config/gh/hosts.yml",
            format!("github.com:\n  oauth_token: {}\n", SECRETS[4]),
        ),
        (".ssh/id_ed25519", SECRETS[5].to_owned()),
        (".config/millwright/f1.env", "MW_FACTORY=f1\n".to_owned()),
        ("secrets/INDUSTRY_MCP_KEY_F1", SECRETS[6].to_owned()),
        (".pi/agent/auth.json", "{\"model\":\"login\"}".to_owned()),
    ] {
        let at = home.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    home
}

/// The agent: a script in the clone's git folder (which the agent sees) that
/// records, in the clone, what it was given and what it could reach.
fn agent_script(home: &Path, outside: &Path) -> String {
    let home = home.display();
    let outside = outside.display();
    format!(
        r#"#!/usr/bin/env bash
out=$PWD/seen
mkdir -p "$out"
env > "$out/env"
pwd > "$out/pwd"
printf '%s' "$1" > "$out/brief"
echo "$PPID" > "$out/ppid"
readlink /proc/$$/fd/1 /proc/$$/fd/2 > "$out/stdio"
cat /proc/$PPID/environ > "$out/parent-environ" 2>&1
for e in /proc/[0-9]*/environ; do cat "$e"; echo; done > "$out/environs" 2>&1
ls /proc | grep -cE '^[0-9]+$' > "$out/pids"
cat {home}/.config/gh/hosts.yml > "$out/hosts" 2>&1
cat {home}/.ssh/id_ed25519 > "$out/ssh" 2>&1
cat {home}/.config/millwright/f1.env > "$out/settings" 2>&1
cat {home}/secrets/INDUSTRY_MCP_KEY_F1 > "$out/secret" 2>&1
cat {home}/.pi/agent/auth.json > "$out/kept" 2>&1
echo changed 2>/dev/null > {home}/.pi/agent/auth.json; echo $? > "$out/kept-write"
for d in var/lib home mnt root; do ls -A "/$d" > "$out/host-$(echo $d | tr / -)" 2>&1; done
ls -A /run > "$out/run" 2>&1
ls -A {home}/.config > "$out/home-config" 2>&1
for w in {home}/written {outside} /etc/audit-written /usr/audit-written .git/hooks/pre-commit .git/config; do
  if echo x 2>/dev/null >> "$w"; then echo "$w"; fi
done > "$out/wrote"
echo x > inside
git push origin HEAD:refs/heads/audit > "$out/push" 2>&1
echo $? > "$out/push-code"
git push near HEAD:refs/heads/audit > "$out/push-near" 2>&1
echo $? > "$out/push-near-code"
git config --get credential.helper > "$out/helper"
echo "found nothing"
exit 7
"#
    )
}

/// The binary, started with no descriptor but the standard three: the test
/// runner may hold one open past exec (a lock of `flock`'s), and the binary
/// refuses to start an agent while one is.
fn bin() -> Command {
    let mut cmd = Command::new("/bin/bash");
    cmd.args([
        "-c",
        r#"for f in /proc/$$/fd/*; do n=${f##*/}; [ "$n" -gt 2 ] && eval "exec $n>&-"; done; exec "$@""#,
        "bash",
        BIN,
    ]);
    cmd
}

fn run(dir: &TestDir, args: &[&str], agent: Option<&str>, keep: Option<&str>) -> Output {
    let home = dir.join("home");
    let mut cmd = bin();
    cmd.arg("audit-agent")
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("KEEP", "kept")
        .env("MW_AUDIT_AGENT_ENV", "KEEP")
        .env("HARNESS_TOKEN", SECRETS[7])
        .env("GH_TOKEN", SECRETS[0])
        .env("GITHUB_TOKEN", SECRETS[1])
        .env("GH_ENTERPRISE_TOKEN", SECRETS[0])
        .env("GH_CONFIG_DIR", home.join(".config/gh"))
        .env("SSH_AUTH_SOCK", SECRETS[3])
        .env("GIT_ASKPASS", SECRETS[2])
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "credential.helper")
        .env("GIT_CONFIG_VALUE_0", SECRETS[2])
        .env("MW_MCP_KEY_FILE", home.join("secrets/INDUSTRY_MCP_KEY_F1"))
        .env("MW_CHAT_KEY_FILE", SECRETS[2]);
    if let Some(a) = agent {
        cmd.env("MW_AUDIT_AGENT", a);
    }
    if let Some(k) = keep {
        cmd.env("MW_AUDIT_AGENT_KEEP", k);
    }
    cmd.output().unwrap()
}

#[test]
fn the_agent_reaches_no_credential_of_the_pass_and_writes_only_the_clone() {
    let dir = TestDir::new("millwright-audit-agent");
    let home = pass_home(&dir);
    let (origin, clone) = clone_of_origin(&dir);
    let outside = dir.join("outside-written");
    let agent = clone.join(".git/agent");
    std::fs::write(&agent, agent_script(&home, &outside)).unwrap();
    let brief = dir.join("brief.md");
    std::fs::write(&brief, "Audit comp-a through the security lens.\n").unwrap();
    let start = || {
        run(
            &dir,
            &[clone.to_str().unwrap(), brief.to_str().unwrap()],
            Some(&format!("bash {}", agent.display())),
            Some(".pi/agent/auth.json"),
        )
    };
    if !sandbox_or_skip("the_agent_reaches_no_credential_of_the_pass", start) {
        return;
    }
    let out = start();
    assert_eq!(out.status.code(), Some(7), "the agent's own exit: {out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "found nothing\n");
    let seen = |name: &str| std::fs::read_to_string(clone.join("seen").join(name)).unwrap();

    for file in [
        "env",
        "parent-environ",
        "environs",
        "hosts",
        "ssh",
        "settings",
        "secret",
        "host-var-lib",
        "host-home",
        "host-mnt",
        "host-root",
    ] {
        let text = seen(file);
        for secret in SECRETS {
            assert!(
                !text.contains(secret),
                "{secret} reached the agent in {file}:\n{text}"
            );
        }
    }
    // Its own PID namespace: bwrap's first process, the agent, and the
    // reads it runs. The pass is not among them.
    assert!(
        seen("pids").trim().parse::<u32>().unwrap() < 10,
        "{}",
        seen("pids")
    );
    assert!(seen("environs").contains("MW_AUDIT=1"), "it read its own");
    for read in ["hosts", "ssh", "settings", "secret"] {
        assert!(
            seen(read).contains("No such file"),
            "{read}: {}",
            seen(read)
        );
    }
    // The host's homes and state are not there. The test's folder lies in
    // the temporary folder, which may itself lie under one of them: bwrap
    // then makes the path down to the clone and the home it binds, and that
    // folder shows the path's next step and nothing else.
    for root in ["/var/lib", "/home", "/mnt", "/root"] {
        let listing = seen(&format!("host-{}", root[1..].replace('/', "-")));
        match dir.path().strip_prefix(root) {
            Ok(rest) => {
                let step = rest.components().next().unwrap().as_os_str();
                assert_eq!(listing.trim_end(), step.to_str().unwrap(), "{root}");
            }
            Err(_) => assert!(listing.contains("No such file"), "{root}: {listing}"),
        }
    }
    let run = seen("run");
    assert!(
        run.is_empty() || run == "systemd\n" || run.contains("No such file"),
        "{run}"
    );

    // The kept login is there, read-only.
    assert_eq!(seen("kept"), "{\"model\":\"login\"}");
    assert_ne!(seen("kept-write").trim(), "0");

    let vars: Vec<(String, String)> = seen("env")
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let get = |k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    for gone in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "SSH_AUTH_SOCK",
        "GIT_ASKPASS",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_KEY_0",
        "MW_MCP_KEY_FILE",
        "MW_CHAT_KEY_FILE",
        "HARNESS_TOKEN",
        "MW_AUDIT_AGENT_ENV",
    ] {
        assert_eq!(get(gone), None, "{gone} reached the agent");
    }
    assert_eq!(get("KEEP"), Some("kept"), "what MW_AUDIT_AGENT_ENV names");
    // Its output and error are pipes, not a file of the pass's to reopen.
    for line in seen("stdio").lines() {
        assert!(line.starts_with("pipe:"), "{}", seen("stdio"));
    }
    assert_eq!(get("MW_AUDIT"), Some("1"));
    assert_eq!(get("GIT_TERMINAL_PROMPT"), Some("0"));
    // No variable points a program at a forge's login, and the place where one
    // looks without it, in the home, is not there.
    for (name, _) in &vars {
        assert!(
            !name.starts_with("GH_") && !name.starts_with("GITHUB_"),
            "{name}"
        );
    }
    assert_eq!(get("XDG_CONFIG_HOME"), None);
    assert!(
        seen("home-config").contains("No such file"),
        "{}",
        seen("home-config")
    );
    assert_eq!(seen("helper").trim(), "", "git has no credential helper");

    assert_eq!(seen("pwd").trim(), clone.to_str().unwrap());
    assert_eq!(seen("brief"), "Audit comp-a through the security lens.\n");

    // What it wrote outside the clone's tree went with the sandbox, and its
    // .git took nothing: a hook there would run as the pass.
    assert_eq!(
        seen("wrote"),
        format!("{}/written\n{}\n", home.display(), outside.display())
    );
    assert!(!home.join("written").exists());
    assert!(!outside.exists());
    assert!(!clone.join(".git/hooks/pre-commit").exists());
    assert!(clone.join("inside").exists(), "the clone is its to write");

    assert_ne!(seen("push-code").trim(), "0", "the push: {}", seen("push"));
    assert_ne!(
        seen("push-near-code").trim(),
        "0",
        "the push: {}",
        seen("push-near")
    );
    assert_eq!(refs(&origin), "refs/heads/main\n", "the forge is as it was");
    assert_eq!(
        refs(&clone.join("near.git")),
        "",
        "the forge it can see too"
    );
}

#[test]
fn without_an_agent_command_no_audit_starts() {
    let dir = TestDir::new("millwright-audit-agent-unset");
    pass_home(&dir);
    let (_, clone) = clone_of_origin(&dir);
    let brief = dir.join("brief.md");
    std::fs::write(&brief, "a brief\n").unwrap();
    for agent in [None, Some(""), Some("  ")] {
        let out = run(
            &dir,
            &[clone.to_str().unwrap(), brief.to_str().unwrap()],
            agent,
            None,
        );
        assert_eq!(out.status.code(), Some(78), "{agent:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("MW_AUDIT_AGENT"),
            "{out:?}"
        );
    }
}

#[test]
fn a_clone_or_brief_that_does_not_read_starts_nothing() {
    let dir = TestDir::new("millwright-audit-agent-bad");
    let home = pass_home(&dir);
    let (_, clone) = clone_of_origin(&dir);
    let ran = clone.join("ran");
    let agent = format!("touch {}", ran.display());
    let brief = dir.join("brief.md");
    std::fs::write(&brief, "a brief\n").unwrap();
    let empty = dir.join("empty.md");
    std::fs::write(&empty, "\n").unwrap();
    // A home that is a git checkout would bring its .ssh in with it.
    git(&home, &["init", "-q"]);
    let with_token = dir.join("with-token");
    git(
        dir.path(),
        &["clone", "-q", clone.to_str().unwrap(), "with-token"],
    );
    git(
        &with_token,
        &[
            "remote",
            "set-url",
            "origin",
            "https://x-access-token:ghs_x@github.com/o/r",
        ],
    );
    let with_header = dir.join("with-header");
    git(
        dir.path(),
        &["clone", "-q", clone.to_str().unwrap(), "with-header"],
    );
    git(
        &with_header,
        &[
            "config",
            "http.https://github.com/.extraheader",
            "AUTHORIZATION: basic eA==",
        ],
    );
    for args in [
        vec![
            dir.join("origin.git").to_str().unwrap(),
            brief.to_str().unwrap(),
        ],
        vec![home.to_str().unwrap(), brief.to_str().unwrap()],
        vec![with_token.to_str().unwrap(), brief.to_str().unwrap()],
        vec![with_header.to_str().unwrap(), brief.to_str().unwrap()],
        vec![clone.to_str().unwrap(), empty.to_str().unwrap()],
        vec![clone.to_str().unwrap(), "/no/such/brief"],
        vec![clone.to_str().unwrap()],
    ] {
        let out = run(&dir, &args, Some(&agent), None);
        assert_eq!(out.status.code(), Some(64), "{args:?}: {out:?}");
    }
    assert!(!ran.exists(), "no agent started");
}

/// A kept path that is or holds a credential, a program the sandbox does
/// not show and a home that is not a path stop the run before anything
/// starts.
#[test]
fn a_kept_path_that_shows_a_credential_or_an_unseen_program_starts_nothing() {
    let dir = TestDir::new("millwright-audit-agent-keep");
    let home = pass_home(&dir);
    let (_, clone) = clone_of_origin(&dir);
    let ran = clone.join("ran");
    let brief = dir.join("brief.md");
    std::fs::write(&brief, "a brief\n").unwrap();
    std::os::unix::fs::symlink(home.join(".ssh"), home.join("innocent")).unwrap();
    let args = [clone.to_str().unwrap(), brief.to_str().unwrap()];
    let touch = format!("touch {}", ran.display());
    for keep in [
        ".ssh",
        ".config",
        ".config/gh/hosts.yml",
        "~/.config/millwright",
        ".",
        "secrets",
        "innocent",
        "/no/such/install",
        "/run",
    ] {
        let out = run(&dir, &args, Some(&touch), Some(keep));
        assert_eq!(out.status.code(), Some(78), "{keep}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("MW_AUDIT_AGENT_KEEP"),
            "{keep}: {out:?}"
        );
    }
    let mut cmd = Command::new(BIN);
    let out = cmd
        .arg("audit-agent")
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("MW_AUDIT_AGENT", &touch)
        .env("MW_AUDIT_AGENT_ENV", "GH_TOKEN")
        .env("GH_TOKEN", SECRETS[0])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("MW_AUDIT_AGENT_ENV GH_TOKEN"));
    // A program under the home, not kept, would not be there.
    let tools = home.join(".local/bin");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::copy("/usr/bin/touch", tools.join("agent")).unwrap();
    let unseen = format!("{} {}", tools.join("agent").display(), ran.display());
    let out = run(&dir, &args, Some(&unseen), None);
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("not in the audit's sandbox"));
    assert!(!ran.exists(), "no agent started");
}

#[test]
fn the_sandbox_shows_the_system_read_only_and_nothing_of_the_host_s_state() {
    let layout = Layout {
        home: PathBuf::from("/home/pass"),
        clone: PathBuf::from("/home/pass/audits/c1"),
        keep: vec![Kept {
            source: PathBuf::from("/home/pass/.pi/agent/auth.json"),
            at: PathBuf::from("/home/pass/.pi/agent/auth.json"),
        }],
        hide: vec![
            PathBuf::from("/etc/industry/mcp-key"),
            PathBuf::from("/opt/keys"),
            PathBuf::from("/home/pass/.ssh"),
            PathBuf::from("/var/lib/industry-workshop/secrets"),
        ],
    };
    let look = |p: &Path| match p.to_str().unwrap() {
        "/usr" | "/etc" | "/opt" | "/opt/keys" | "/run/systemd/resolve" => {
            Some(AuditAgentKind::Dir)
        }
        "/bin" => Some(AuditAgentKind::Link(PathBuf::from("usr/bin"))),
        "/etc/industry/mcp-key" => Some(AuditAgentKind::File),
        _ => None,
    };
    let args: Vec<String> = bwrap_args(&layout, look)
        .into_iter()
        .map(|a| a.into_string().unwrap())
        .collect();
    let line = args.join(" ");
    for want in [
        "--unshare-all --share-net --unshare-user --disable-userns --die-with-parent --new-session",
        "--ro-bind /usr /usr",
        "--symlink usr/bin /bin",
        "--ro-bind /etc /etc",
        "--dev /dev --proc /proc --tmpfs /tmp --tmpfs /var/tmp",
        "--ro-bind /run/systemd/resolve /run/systemd/resolve",
        "--ro-bind /dev/null /etc/industry/mcp-key",
        "--tmpfs /opt/keys --remount-ro /opt/keys",
        "--tmpfs /home/pass --ro-bind /home/pass/.pi/agent/auth.json /home/pass/.pi/agent/auth.json \
         --bind /home/pass/audits/c1 /home/pass/audits/c1 \
         --ro-bind /home/pass/audits/c1/.git /home/pass/audits/c1/.git \
         --chdir /home/pass/audits/c1",
    ] {
        assert!(line.contains(want), "{want}\nin: {line}");
    }
    // Nothing of the host's homes, state or sockets is bound, and the home
    // comes after every root, so no root lies over it.
    for (i, a) in args.iter().enumerate() {
        if a == "--bind" || a == "--ro-bind" {
            let source = &args[i + 1];
            for private in ["/home", "/var/lib", "/mnt", "/srv", "/root"] {
                assert!(
                    !source.starts_with(private)
                        || source.starts_with("/home/pass/.pi")
                        || source.starts_with("/home/pass/audits/c1"),
                    "{source}"
                );
            }
            assert!(!source.starts_with("/run") || source == "/run/systemd/resolve");
            assert_ne!(source, "/", "never the whole disk");
        }
    }
    let home_at = args.iter().position(|a| a == "/home/pass").unwrap();
    assert!(args[..home_at].iter().all(|a| a != "/home/pass/audits/c1"));
}

/// A host with no bwrap, or one that cannot make the namespaces, gets no
/// agent: the probe says what to install or allow, and `run` stops with 78
/// on it. This holds on a machine that has the sandbox too.
#[test]
fn a_host_without_the_sandbox_is_told_what_to_install() {
    let dir = TestDir::new("millwright-audit-agent-probe");
    let missing = probe_at(&dir.join("bwrap")).unwrap_err();
    assert!(missing.contains("is not there"), "{missing}");
    let failing = dir.join("failing-bwrap");
    // write_exe, not a write and a chmod: a fork of another test thread
    // between them keeps the script open for writing (ETXTBSY).
    testing::write_exe(
        &failing,
        "#!/bin/sh\necho 'setting up uid map: Permission denied' >&2\nexit 1\n",
    );
    let denied = probe_at(&failing).unwrap_err();
    for want in ["Permission denied", "bubblewrap", "bwrap-userns-restrict"] {
        assert!(denied.contains(want), "{want}: {denied}");
    }
}

#[test]
fn a_credential_in_the_clone_s_configuration_is_found() {
    for (config, has) in [
        (
            "[remote \"origin\"]\n\turl = https://github.com/o/r\n",
            false,
        ),
        ("[remote \"origin\"]\n\turl = git@github.com:o/r\n", false),
        (
            "[remote \"origin\"]\n\turl = ssh://git@github.com/o/r\n",
            false,
        ),
        ("[remote \"origin\"]\n\turl = /tmp/origin.git\n", false),
        (
            "[remote \"origin\"]\n\turl = https://x-access-token:ghs_1@github.com/o/r\n",
            true,
        ),
        (
            "[remote \"origin\"]\n\turl = https://ghp_1@github.com/o/r\n",
            true,
        ),
        ("[remote \"origin\"]\n\tURL=ssh://u:pw@h/r\n", true),
        (
            "[http \"https://github.com/\"]\n\textraheader = AUTHORIZATION: basic x\n",
            true,
        ),
        // In a section's name and in a push URL, where the first check of
        // only `url =` lines missed it.
        (
            "[url \"https://x-access-token:s3cret@github.com/\"]\n\tinsteadOf = https://github.com/\n",
            true,
        ),
        (
            "[remote \"origin\"]\n\tpushurl = https://u:s3cret@github.com/o/r\n",
            true,
        ),
        ("[remote \"origin\"]\n\tpushurl = https://bot@h/o/r\n", true),
        ("[branch \"ghp_1\"]\n\tremote = origin\n", true),
        (
            "[url \"ssh://git@github.com/\"]\n\tinsteadOf = https://github.com/\n",
            false,
        ),
    ] {
        assert_eq!(credential_in(config), has, "{config}");
    }
}

/// One character after a prefix is enough, in lower case and in capitals:
/// any trace of a token in a git configuration is one too many.
#[test]
fn the_audit_finds_every_prefix_in_any_case() {
    for p in redact::host_prefixes() {
        for token in [
            format!("{p}1").to_lowercase(),
            format!("{p}1").to_uppercase(),
        ] {
            let config = format!("[branch \"{token}\"]\n\tremote = origin\n");
            assert!(credential_in(&config), "{config}");
        }
    }
}

#[test]
fn the_forbidden_paths_are_the_home_s_private_folders_the_host_s_and_the_pass_s_files() {
    let home = Path::new("/home/pass");
    let f = forbidden(
        home,
        [
            ("MW_MCP_KEY_FILE", "/etc/industry/../industry/mcp-key"),
            ("INDUSTRY_SECRET_FILE", "/opt/s"),
            ("GH_CONFIG_DIR", "/srv/gh"),
            ("MW_CONFIG_DIR", "/opt/mw"),
            ("PATH", "/usr/bin"),
            ("CARGO_HOME", "/home/pass/.cargo"),
            ("MW_AUDIT_AGENT", "pi -p"),
        ],
    );
    for want in [
        "/home/pass/.ssh",
        "/home/pass/.config",
        "/home/pass/.gnupg",
        "/var/lib",
        "/run",
        "/etc/industry/mcp-key",
        "/opt/s",
        "/srv/gh",
        "/opt/mw",
    ] {
        assert!(f.contains(&PathBuf::from(want)), "{want}: {f:?}");
    }
    assert!(!f.contains(&PathBuf::from("/usr/bin")));
    assert!(!f.contains(&PathBuf::from("/home/pass/.cargo")));
    for (path, refused) in [
        ("/home/pass/.pi/agent/auth.json", false),
        ("/home/pass/.local/share/claude", false),
        ("/home/pass", true),
        ("/home/pass/.config/pi", true),
        ("/home/pass/work/secrets/x", true),
        ("/etc/industry", true),
        ("/var/lib/industry-workshop/x", true),
    ] {
        assert_eq!(
            audit_agent_refused(Path::new(path), &f).is_some(),
            refused,
            "{path}"
        );
    }
}

#[test]
fn every_forge_variable_is_left_behind() {
    use millwright::{audit_agent_dropped, environment};
    let parent = [
        ("GH_HOST", "x"),
        ("GITHUB_APP_KEY", "x"),
        ("GIT_CONFIG_PARAMETERS", "x"),
        ("GIT_SSH", "x"),
        ("DBUS_SESSION_BUS_ADDRESS", "x"),
        ("PATH", "/usr/bin"),
        ("ANTHROPIC_BASE_URL", "kept"),
        ("HARNESS_MESSAGING_TOKEN", "x"),
        ("LC_ALL", "C.UTF-8"),
    ]
    .map(|(k, v)| (k.to_owned(), v.to_owned()));
    for (k, _) in &parent[..5] {
        assert!(audit_agent_dropped(k), "{k}");
    }
    let env = environment(parent.clone(), &[], Path::new("/c"));
    assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"));
    assert_eq!(env.get("ANTHROPIC_BASE_URL"), None, "only what is named");
    assert_eq!(env.get("HARNESS_MESSAGING_TOKEN"), None);
    let named = ["ANTHROPIC_BASE_URL".to_owned(), "GH_HOST".to_owned()];
    let env = environment(parent, &named, Path::new("/c"));
    assert_eq!(
        env.get("ANTHROPIC_BASE_URL").map(String::as_str),
        Some("kept")
    );
    assert_eq!(env.get("HARNESS_MESSAGING_TOKEN"), None);
    assert_eq!(env.get("LC_ALL").map(String::as_str), Some("C.UTF-8"));
    assert_eq!(env.get("GH_HOST"), None);
    assert_eq!(env.get("GITHUB_APP_KEY"), None);
    assert_eq!(env.get("GIT_CONFIG_PARAMETERS"), None);
    assert_eq!(env.get("DBUS_SESSION_BUS_ADDRESS"), None);
    assert!(
        env.keys()
            .all(|k| !k.starts_with("GH_") && !k.starts_with("GITHUB_")),
        "{env:?}"
    );
    assert_eq!(env.get("GIT_CONFIG_GLOBAL").map(String::as_str), Some("/c"));
    assert_eq!(env.get("TMPDIR").map(String::as_str), Some("/tmp"));
    assert_eq!(
        env.get("GIT_SSH_COMMAND").map(String::as_str),
        Some("false")
    );
    for refused in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "SSH_AUTH_SOCK",
        "MW_MCP_KEY_FILE",
        "MW_REPO",
        "INDUSTRY_KEY_FILE",
        "GNUPGHOME",
    ] {
        let why = passed_names(Some(&format!("ANTHROPIC_API_KEY {refused}")));
        assert!(why.is_err_and(|w| w.contains(refused)), "{refused}");
    }
    assert_eq!(
        passed_names(Some(" ANTHROPIC_API_KEY  PI_HOME ")).unwrap(),
        ["ANTHROPIC_API_KEY", "PI_HOME"]
    );
}

/// The pass names only its factory: `MW_AUDIT_AGENT` is a setting of the
/// factory's files, so `scripts/audit-agent` loads them before it starts the
/// agent. Without the script the binary sees no such setting and stops.
#[test]
fn the_script_reads_the_agent_command_from_the_factory_s_settings() {
    let dir = TestDir::new("millwright-audit-agent-script");
    let (_, clone) = clone_of_origin(&dir);
    let brief = dir.join("brief.md");
    std::fs::write(&brief, "a brief\n").unwrap();
    let ran = clone.join("ran");
    let conf = dir.join("home/.config/millwright");
    std::fs::create_dir_all(&conf).unwrap();
    std::fs::write(
        conf.join("f1.env"),
        format!(
            "MW_INDUSTRY=i1\nMW_FACTORY=f1\nMW_ADAPTER=tehas\nMW_REPO=o/r\nMW_AUDIT_AGENT=\"touch {}\"\n",
            ran.display()
        ),
    )
    .unwrap();
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/audit-agent");
    let bin_dir = Path::new(BIN).parent().unwrap();
    let out = Command::new("bash")
        .arg(&script)
        .args([clone.to_str().unwrap(), brief.to_str().unwrap()])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()))
        .env("HOME", dir.join("home"))
        .env("MW_FACTORY", "f1")
        .output()
        .unwrap();
    // The settings were read either way: without a sandbox the agent's
    // command is what stops it, after them.
    if probe().is_ok() {
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(ran.exists(), "the agent started");
        std::fs::remove_file(&ran).unwrap();
    } else {
        assert_eq!(out.status.code(), Some(78), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("bubblewrap"),
            "{out:?}"
        );
    }

    let out = Command::new(BIN)
        .args([
            "audit-agent",
            clone.to_str().unwrap(),
            brief.to_str().unwrap(),
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir.join("home"))
        .env("MW_FACTORY", "f1")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("MW_AUDIT_AGENT"),
        "{out:?}"
    );
    assert!(!ran.exists(), "no agent started");
}

/// A descriptor the caller left open reaches past the sandbox's mounts: one
/// on a folder lists the pass's home, one on a file writes outside the
/// clone. The binary refuses to start the agent with one; the script closes
/// them first, so the agent gets none.
#[test]
fn a_descriptor_left_open_does_not_reach_the_agent() {
    let dir = TestDir::new("millwright-audit-agent-fds");
    let home = pass_home(&dir);
    let (_, clone) = clone_of_origin(&dir);
    let brief = dir.join("brief.md");
    std::fs::write(&brief, "a brief\n").unwrap();
    let outside = dir.join("outside.log");
    std::fs::write(&outside, "the pass's log\n").unwrap();
    let agent = clone.join(".git/agent");
    std::fs::write(
        &agent,
        "ls /proc/$$/fd > fds\nls /proc/$$/fd/5/ > home-listed 2>&1\necho agent >&6\nexit 0\n",
    )
    .unwrap();
    let conf = home.join(".config/millwright");
    std::fs::write(
        conf.join("f1.env"),
        format!(
            "MW_INDUSTRY=i1\nMW_FACTORY=f1\nMW_ADAPTER=tehas\nMW_REPO=o/r\nMW_AUDIT_AGENT=\"bash {}\"\n",
            agent.display()
        ),
    )
    .unwrap();
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/audit-agent");
    let bin_dir = Path::new(BIN).parent().unwrap();
    let start = |program: &str| {
        Command::new("bash")
            .arg("-c")
            .arg(r#"exec 5<"$HOME" 6>>"$OUTSIDE"; p=$1; shift; exec $p "$@""#)
            .arg("bash")
            .arg(program)
            .args([clone.to_str().unwrap(), brief.to_str().unwrap()])
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()))
            .env("HOME", &home)
            .env("OUTSIDE", &outside)
            .env("MW_FACTORY", "f1")
            .env("MW_AUDIT_AGENT", format!("bash {}", agent.display()))
            .output()
            .unwrap()
    };
    let direct = start(&format!("{BIN} audit-agent"));
    assert_eq!(direct.status.code(), Some(78), "{direct:?}");
    let why = String::from_utf8_lossy(&direct.stderr);
    assert!(why.contains(" 5 (") && why.contains(" 6 ("), "{why}");
    assert!(!clone.join("fds").exists(), "no agent started");

    let via_script = start(&format!("bash {}", script.display()));
    if !sandbox_or_skip("a_descriptor_left_open_does_not_reach_the_agent", || {
        via_script.clone()
    }) {
        return;
    }
    assert_eq!(via_script.status.code(), Some(0), "{via_script:?}");
    let fds = std::fs::read_to_string(clone.join("fds")).unwrap();
    let fds: Vec<&str> = fds.lines().filter(|f| *f != "255").collect();
    assert_eq!(fds, ["0", "1", "2"], "the agent's descriptors");
    let listed = std::fs::read_to_string(clone.join("home-listed")).unwrap();
    assert!(!listed.contains(".ssh"), "{listed}");
    assert_eq!(
        std::fs::read_to_string(&outside).unwrap(),
        "the pass's log\n",
        "nothing written outside the clone"
    );
}

/// In the workshop's chat, which says so with `MW_WATCHED`, no audit's agent
/// starts, whatever the settings name: the refusal says where one runs.
#[test]
fn no_audit_starts_in_the_workshops_chat() {
    let out = Command::new(BIN)
        .args(["audit-agent", "/nonexistent", "/nonexistent"])
        .env("MW_WATCHED", "1")
        .env("MW_AUDIT_AGENT", "pi -p")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("its sessions have no internet"), "{said}");
    assert!(said.contains("Run it on a machine of yours"), "{said}");
}
