//! `industry factory upgrade` from the command line: what it refuses
//! before it touches a machine, and the journal lines it leaves.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;

/// A settings checkout with one factory, `a`, at a tag, made from a release,
/// and its tokens outside it: the files `lifecycle.rs`'s `Dirs::release`
/// writes.
struct Checkout {
    root: testing::TestDir,
    repo: PathBuf,
    secrets: PathBuf,
}

impl Checkout {
    fn release(tag: &str) -> Checkout {
        let root = testing::TestDir::new("industry-lifecycle-test");
        let repo = root.join("repo");
        let secrets = root.join("secrets");
        let dir = repo.join("factories/a");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        let from = format!("release_repo = {:?}", "tehas-app/tehas-factory");
        // The vendored kit opens the adapter upstream, so an upgrade is
        // asked for the upstream before a tag is read: the checkout names
        // the gateway's adapter listener, with the certificate of the
        // settings tests copied into the tree for the load to read its pins.
        let cert = repo.join("adapter-cert.pem");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../settings/tests/fixtures/adapter-upstream/current.pem"),
            &cert,
        )
        .unwrap();
        std::fs::write(
            repo.join("industry.toml"),
            format!(
                "[github]\napp_id = 123456\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n{from}\n\n\
                 [pool.main]\nceiling = 1\nmax_wait = 86400\n\n\
                 [size.small]\ncpus = 4\nmemory_gib = 8\nconcurrency = 3\n\n\
                 [gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480\"\n\
                 adapter_listen = \"192.0.2.1:8481\"\nadapter_name = \"gw.example.org\"\n\
                 adapter_cert = \"{}\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n",
                cert.display()
            ),
        )
        .unwrap();
        std::fs::write(
            repo.join("models.json"),
            r#"{"providers":{"fleet":{"baseUrl":"http://192.0.2.1:8480/v1","apiKey":"$TEHAS_MODEL_KEY_FLEET","models":[{"id":"m"}]}}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("factory.toml"), factory_toml(tag)).unwrap();
        std::fs::write(
            dir.join("instance.env"),
            "TEHAS_REPO=acme/a\nTEHAS_CONTROL_ISSUE=7\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("models.json"),
            r#"{"providers":{"local":{"baseUrl":"https://models.example/v1","apiKey":"unused"}}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        let env = secrets.join("a.env");
        std::fs::write(&env, key_line()).unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
        Checkout {
            root,
            repo,
            secrets,
        }
    }

    /// Where the test's `logger` writes, one line per call.
    fn journal_path(&self) -> PathBuf {
        self.root.join("journal")
    }

    /// What `factories/a/factory.toml` says now.
    fn factory(&self) -> String {
        std::fs::read_to_string(self.repo.join("factories/a/factory.toml")).unwrap()
    }
}

fn key_line() -> String {
    use base64::Engine;
    let pem = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
    format!(
        "INDUSTRY_GITHUB_APP_KEY={}\n",
        base64::engine::general_purpose::STANDARD.encode(pem)
    )
}

fn factory_toml(tag: &str) -> String {
    format!("tag = {tag:?}\npool = \"main\"\nsize = \"small\"\n")
}

/// Run the command itself against the settings of `d`: its exit code and
/// its error. A `logger`, an `incus` and a `runuser` of the test's come
/// first on the PATH, so the command writes nothing to the test machine's
/// journal and touches no machine; what it gave `logger` is in
/// `d.journal_path()`. The `runuser` is the fake machine's host: it accepts
/// only the host's one line for a run as a user, `-u <user> -- <cmd>`, and
/// answers it as that user would, by running the command here, in a
/// checkout the test's own user owns. The build machine holds no industry
/// user, and a real one answers git about its own checkout as its owner,
/// which is what the command's check of the checkout asks (#2357). Any
/// other line is refused with exit 1, so a command that asked the machine
/// another way fails the test that ran it rather than passing on a fake
/// that guessed.
fn command(d: &Checkout, tag: &str) -> (i32, String) {
    let bin = d.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let scripts = [
        (
            "logger",
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
                d.journal_path().display()
            ),
        ),
        (
            "incus",
            "#!/bin/sh\necho 'Error: not allowed in this test' >&2\nexit 1\n".to_owned(),
        ),
        (
            "runuser",
            "#!/bin/sh\n\
             if [ \"$1\" = -u ] && [ \"$3\" = -- ]; then shift 3; exec \"$@\"; fi\n\
             echo 'fake runuser: not the line for a run as a user' >&2\n\
             exit 1\n"
                .to_owned(),
        ),
    ];
    for (name, text) in scripts {
        let path = bin.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::var("PATH").unwrap_or_default();
    let out = process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["factory", "upgrade", "a", "--repo"])
        .arg(&d.repo)
        .arg("--secrets")
        .arg(&d.secrets)
        .arg("--tag")
        .arg(tag)
        .env("PATH", format!("{}:{path}", bin.display()))
        .output()
        .expect("the command runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Run `script` in the settings checkout, failing the test when it fails.
fn sh(dir: &Path, script: &str) {
    let out = process::Command::new("bash")
        .arg("-c")
        .arg(script)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_tag_that_is_not_a_release_tag_exits_78_and_writes_nothing() {
    let d = Checkout::release("v2.30.0");
    let (code, err) = command(&d, "0.9");
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("release tag"), "{err}");
    assert_eq!(d.factory(), factory_toml("v2.30.0"), "nothing was written");
    let journal = std::fs::read_to_string(d.journal_path()).unwrap_or_default();
    let lines: Vec<_> = journal.lines().collect();
    assert_eq!(lines.len(), 2, "{journal}");
    assert!(lines[0].starts_with("-t industry-factory -- "), "{journal}");
    assert!(
        lines[0].ends_with(" factory upgrade a: started"),
        "{journal}"
    );
    assert!(
        lines[1].contains(" factory upgrade a: stopped: "),
        "{journal}"
    );
}

#[test]
fn an_uncommitted_factory_toml_exits_78_and_writes_nothing() {
    let d = Checkout::release("v2.30.0");
    sh(
        &d.repo,
        "git init -q -b main . && git add factories/a/factory.toml industry.toml \
         && git -c user.name=Test -c user.email=test@example.org commit -qm factory",
    );
    // A person's edit that is not committed yet.
    std::fs::write(
        d.repo.join("factories/a/factory.toml"),
        factory_toml("v2.31.9"),
    )
    .unwrap();
    let (code, err) = command(&d, "v2.31.0");
    assert_eq!(code, 78, "{err}");
    assert!(err.contains("not committed"), "{err}");
    assert_eq!(
        d.factory(),
        factory_toml("v2.31.9"),
        "the edit is left to its author"
    );
}
