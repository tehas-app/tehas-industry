//! `cargo xtask config-check --settings <path>`, on the cleaned fixture
//! tree in tests/fixtures/config-check: acme holds every key 2.0 ignores
//! and a factory's setting the rewrite takes out, example-org loads as it
//! is, and broken has no `[backend]`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config-check")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// The adapter listener's lines, with the certificate copied into the tree
/// beside the settings: the load reads its pins and never the key. The
/// vendored kit's words open the upstream, so every factory a render makes
/// is asked for the two lines and the settings must give an upstream; the
/// factories stay on releases before the kit's, so the render writes
/// neither line.
fn with_adapter(dir: &testing::TestDir, instance: &str) {
    let toml = dir.join(instance).join("industry.toml");
    let cert = dir.join(instance).join("adapter-cert.pem");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/adapter-upstream/current.pem"),
        &cert,
    )
    .unwrap();
    let lines = format!(
        "adapter_listen = \"192.0.2.1:8481\"\nadapter_name = \"gw.example.org\"\n\
         adapter_cert = \"{}\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n",
        cert.display()
    );
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = if text.contains("[gateway]") {
        text.replace(
            "url = \"http://192.0.2.1:8480\"\n",
            &format!("url = \"http://192.0.2.1:8480\"\n{lines}"),
        )
    } else {
        format!(
            "{text}\n[gateway]\nlisten = \"192.0.2.1:8480\"\n\
             url = \"http://192.0.2.1:8480\"\n{lines}"
        )
    };
    std::fs::write(&toml, text).unwrap();
    // With a [gateway], industry's models.json is the factories' default,
    // so a tree without one loads no further than its own file.
    let models = dir.join(instance).join("models.json");
    if !models.exists() {
        std::fs::write(
            &models,
            "{\"providers\":{\"fleet\":{\"baseUrl\":\"http://192.0.2.1:8480/v1\",\
             \"apiKey\":\"$TEHAS_MODEL_KEY_GATEWAY\",\
             \"models\":[{\"id\":\"qwen3.8-flash-next\",\"contextWindow\":262144}]}}}",
        )
        .unwrap();
    }
}

/// A settings checkout holding the fixture instances `names`, each with a
/// named adapter listener for the upstream the vendored kit opens.
fn checkout(names: &[&str]) -> testing::TestDir {
    // The name holds no `sk-`: the tree path goes into the settings as the
    // certificate's path, and a value with `sk-` and 16 more reads as a
    // model key, which the load refuses. "task" would hide one in its
    // ending.
    let dir = testing::TestDir::new("config-check-tree");
    for n in names {
        copy(&fixtures().join(n), &dir.join(n));
        with_adapter(&dir, n);
    }
    dir
}

/// Every file under `dir`, with its text.
fn files(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.push((p.clone(), std::fs::read_to_string(&p).unwrap()));
        }
    }
    out.sort();
    out
}

fn xtask(args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .output()
        .unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn each_instance_is_rewritten_on_a_copy_and_loaded() {
    let dir = checkout(&["acme", "example-org"]);
    let before = files(&dir);
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), None);
    assert!(!checked.failed, "{:#?}", checked.lines);
    assert_eq!(
        checked.lines[0],
        "changed acme: factories/acme-web/instance.env: TEHAS_FIXER_LOGIN dropped: millwright's \
         name before the rename, which nothing reads"
    );
    // Every key 2.0 ignores is a note, in the order of the file structs, and
    // fails nothing.
    let notes: Vec<&str> = checked.lines[1..10]
        .iter()
        .map(|l| {
            let l = l
                .strip_prefix("note acme: ")
                .unwrap_or_else(|| panic!("{l}"));
            l.split(" is ignored, ").next().unwrap()
        })
        .collect();
    assert_eq!(
        notes,
        [
            "industry.toml: [concierge]",
            "industry.toml: [mcp]",
            "industry.toml: [[app]]",
            "industry.toml: [disk] pause_above",
            "industry.toml: [disk] pause_undo",
            "industry.toml: [disk] pause_free_bytes",
            "industry.toml: [workshop] host_label",
            "industry.toml: [workshop] terminal_chat",
            "factories/acme-web/factory.toml: [workshop] retract_links",
        ]
    );
    assert_eq!(
        checked.lines[10..],
        [
            "pass acme/acme-web",
            "pass acme",
            "pass example-org/web",
            "pass example-org"
        ]
    );
    assert_eq!(files(&dir), before, "the checkout is only read");
}

#[test]
fn an_instance_that_does_not_load_fails_with_its_reason() {
    let dir = checkout(&["broken", "example-org"]);
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), None);
    assert!(checked.failed);
    assert_eq!(
        checked.lines,
        [
            "fail broken: industry.toml: no [backend]",
            "pass example-org/web",
            "pass example-org"
        ]
    );
}

/// The load refuses a factory's own `instance.env` that holds the login
/// line, the fifth of the adapter upstream's block and industry's to
/// write, and the config check fails the instance with the load's
/// reason: a hand written `TEHAS_BOT_LOGIN` stops the check by name,
/// never by value, before a render would write anything.
#[test]
fn an_instance_holding_the_login_line_fails_with_the_load_s_reason() {
    let dir = checkout(&["example-org"]);
    let env = dir.join("example-org/factories/web/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(&env, format!("{text}TEHAS_BOT_LOGIN=hand[bot]\n")).unwrap();
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), None);
    assert!(checked.failed);
    assert!(
        checked.lines.iter().any(|l| {
            l.starts_with("fail example-org:")
                && l.contains("factories/web/instance.env")
                && l.contains("TEHAS_BOT_LOGIN is industry's to write")
                && l.contains("take it out")
        }),
        "{:#?}",
        checked.lines
    );
    assert!(
        !checked.lines.iter().any(|l| l.contains("hand[bot]")),
        "{:#?}",
        checked.lines
    );
}

/// Each factory loaded has its own line, in name order, before its
/// instance's, so the lines show what the check covered.
#[test]
fn each_factory_loaded_has_its_line_before_the_instance() {
    let dir = checkout(&["example-org"]);
    let factories = dir.join("example-org/factories");
    copy(&factories.join("web"), &factories.join("api"));
    let env = factories.join("api/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(&env, text.replace("example-org/web", "example-org/api")).unwrap();
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), None);
    assert_eq!(
        checked.lines,
        [
            "pass example-org/api",
            "pass example-org/web",
            "pass example-org"
        ]
    );
}

#[test]
fn a_tree_with_no_instance_fails() {
    let dir = testing::TestDir::new("xtask-config-check-empty");
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), None);
    assert!(checked.failed);
    assert_eq!(checked.lines.len(), 1);
    assert!(
        checked.lines[0].ends_with(": no instance directory (one with industry.toml) under it")
    );
}

#[test]
fn the_instance_is_named_by_its_directory() {
    let dir = checkout(&["example-org"]);
    let one = dir.join("example-org");
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&one, &scratch.join("copies"), None);
    assert_eq!(checked.lines, ["pass example-org/web", "pass example-org"]);
    // A directory under an instance is not searched for another.
    copy(&fixtures().join("broken"), &one.join("docs/nested"));
    let checked = xtask::config_check(&dir, &scratch.join("again"), None);
    assert_eq!(checked.lines, ["pass example-org/web", "pass example-org"]);
}

#[test]
fn the_exit_status_says_pass_fail_or_no_settings() {
    let (code, out) = xtask(&["config-check"]);
    assert_eq!((code, out.as_str()), (Some(78), ""));
    let (code, _) = xtask(&["config-check", "--settings"]);
    assert_eq!(code, Some(78));
    let missing = testing::TestDir::new("xtask-config-check-missing");
    let (code, _) = xtask(&[
        "config-check",
        "--settings",
        &missing.join("none").display().to_string(),
    ]);
    assert_eq!(code, Some(78));

    let good = checkout(&["example-org"]);
    let (code, out) = xtask(&["config-check", "--settings", &good.display().to_string()]);
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "pass example-org/web\npass example-org\n")
    );

    let bad = checkout(&["broken"]);
    let (code, out) = xtask(&["config-check", "--settings", &bad.display().to_string()]);
    assert_eq!(
        (code, out.as_str()),
        (Some(1), "fail broken: industry.toml: no [backend]\n")
    );
}

// --- The render -----------------------------------------------------------------

/// The `models.json` and the roles of provision's models test
/// (`models_reach_the_pushed_instance_env_and_tehas_setup` in
/// crates/provision/tests/it/create.rs), on example-org's factory.
fn with_models(dir: &Path) {
    let web = dir.join("example-org/factories/web");
    std::fs::write(
        web.join("models.json"),
        r#"{"providers":{"local":{"baseUrl":"https://models.example/v1","apiKey":"$TEHAS_MODEL_KEY_LOCAL","models":[{"id":"small-model"}]},"big":{"baseUrl":"https://big.example/v1","apiKey":"$TEHAS_MODEL_KEY_LOCAL","models":[{"id":"coder"}]}}}"#,
    )
    .unwrap();
    let toml = web.join("factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[models]\ndefault = \"coder\"\nops = \"small-model\"\n"),
    )
    .unwrap();
}

#[test]
fn the_render_writes_what_provision_pushes() {
    let dir = checkout(&["acme", "example-org"]);
    with_models(&dir);
    let before = files(&dir);
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let out = scratch.join("render");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), Some(&out));
    assert!(!checked.failed, "{:#?}", checked.lines);
    let env = std::fs::read_to_string(out.join("web/instance.env")).unwrap();
    // The block provision's models test pins, in the same order.
    assert!(
        env.contains(
            "# Set by industry from [models].\nPI_ENSEMBLE_SUBAGENT_MODEL=coder\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=big\nPI_ENSEMBLE_MODEL_OPS=small-model\n\
             PI_ENSEMBLE_PROVIDER_OPS=local\n"
        ),
        "{env}"
    );
    assert_eq!(
        env,
        "TEHAS_REPO=example-org/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"bob\"\n\
         # Set by industry from [models].\nPI_ENSEMBLE_SUBAGENT_MODEL=coder\n\
         PI_ENSEMBLE_SUBAGENT_PROVIDER=big\nPI_ENSEMBLE_MODEL_OPS=small-model\n\
         PI_ENSEMBLE_PROVIDER_OPS=local\n\
         # Set by industry: the dashboard listens on every address of the machine.\n\
         TEHAS_HOST_ADDR=0.0.0.0\n\
         # Set by industry: the app it acts as.\nTEHAS_GITHUB_APP_ID=2\n\
         # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n",
        "the size's line stays last"
    );
    // The factory's own models.json goes as it is; the millwright's files
    // never reach an instance, and a factory on the gateway gets industry's
    // models.json at the gateway, each key named by its variable.
    let names = |f: &str| -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(out.join(f))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        n.sort();
        n
    };
    assert_eq!(
        names("web"),
        ["env.redacted", "instance.env", "models.json"]
    );
    // A factory with its own models.json pushes no gateway key.
    assert_eq!(
        std::fs::read_to_string(out.join("web/env.redacted")).unwrap(),
        ""
    );
    assert_eq!(
        std::fs::read(out.join("web/models.json")).unwrap(),
        std::fs::read(dir.join("example-org/factories/web/models.json")).unwrap()
    );
    assert_eq!(
        names("acme-web"),
        ["env.redacted", "instance.env", "models.json"]
    );
    let gateway = std::fs::read_to_string(out.join("acme-web/models.json")).unwrap();
    assert!(
        gateway.contains("\"baseUrl\": \"http://192.0.2.1:8480/main/v1\"")
            && gateway.contains("\"apiKey\": \"$TEHAS_MODEL_KEY_"),
        "{gateway}"
    );
    // The gateway's key for each provider of industry's models.json, then
    // the MCP key of the chat that reads it: by name
    // alone, never quoted, for tehas's config-check --env.
    let redacted = std::fs::read_to_string(out.join("acme-web/env.redacted")).unwrap();
    assert_eq!(
        redacted,
        "TEHAS_MODEL_KEY_FLEET=<redacted>\nTEHAS_MCP_KEYS=<redacted>\n"
    );
    assert!(gateway.contains("$TEHAS_MODEL_KEY_FLEET"), "{gateway}");
    assert!(
        !redacted.contains('\'') && !redacted.contains('"'),
        "never quoted"
    );
    let acme = std::fs::read_to_string(out.join("acme-web/instance.env")).unwrap();
    assert!(acme.ends_with("TEHAS_MAX_CYCLES=1\n"), "{acme}");
    assert!(settings::secrets_in_env(&acme).is_empty(), "{acme}");
    assert!(
        checked.lines.contains(&format!(
            "rendered example-org/web: {}",
            out.join("web").display()
        )),
        "{:#?}",
        checked.lines
    );
    assert_eq!(files(&dir), before, "the checkout is only read");
}

/// A factory moved onto a release past the vendored kit's, beside the
/// named listener: its client certificate and key, the p256 fixture's, are
/// copied beside the tree and pinned in its `factory.toml`, as a push on
/// the upstream path reads and checks them (#2634).
fn past_the_kit(dir: &testing::TestDir, instance: &str, factory: &str) {
    use std::os::unix::fs::PermissionsExt;
    let keys = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../settings/tests/fixtures/adapter-upstream/keys");
    let read = |ext: &str| std::fs::read(keys.join(format!("p256.{ext}"))).unwrap();
    let spki = String::from_utf8(read("spki")).unwrap().trim().to_owned();
    let client = dir.join(instance).join("client");
    std::fs::create_dir_all(&client).unwrap();
    let cert = client.join("client.pem");
    let key = client.join("client.key");
    std::fs::write(&cert, read("pem")).unwrap();
    std::fs::write(&key, read("key")).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let toml = dir
        .join(instance)
        .join("factories")
        .join(factory)
        .join("factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!(
            "{}adapter_spki = [\"{spki}\"]\nadapter_client_cert = \"{}\"\nadapter_client_key = \"{}\"\n",
            text.replace("tag = \"v2.0.0-rc.1\"", "tag = \"v2.31.0\""),
            cert.display(),
            key.display()
        ),
    )
    .unwrap();
}

/// The vendored kit is the one whose words open the upstream and the
/// login's line: the render of a factory past the kit opens the block to
/// its five lines, the login the command's stand-in under the comment
/// that names it. The closed path, four lines and no login line
/// anywhere, is held by the render's own laws in src/config_check.rs,
/// which open and close the word by hand.
#[test]
fn the_render_of_a_factory_past_the_kit_writes_the_five_lines_and_the_stand_in() {
    let dir = checkout(&["example-org"]);
    past_the_kit(&dir, "example-org", "web");
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let out = scratch.join("render");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), Some(&out));
    assert!(!checked.failed, "{:#?}", checked.lines);
    let env = std::fs::read_to_string(out.join("web/instance.env")).unwrap();
    assert!(
        env.contains(
            "# Set by industry: the gateway's adapter listener, its pins, \
             the client certificate and the login its tokens act as.\n\
             TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n"
        ),
        "{env}"
    );
    assert!(
        env.contains("TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n"),
        "{env}"
    );
    assert!(
        env.contains("TEHAS_BOT_LOGIN=\"industry-app-stand-in[bot]\"\n"),
        "{env}"
    );
    assert!(
        env.ends_with("# Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n"),
        "{env}"
    );
}

#[test]
fn nothing_is_rendered_for_an_instance_that_fails() {
    let dir = checkout(&["broken", "example-org"]);
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let out = scratch.join("render");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), Some(&out));
    assert!(checked.failed);
    assert_eq!(
        std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        ["web"],
        "example-org's web alone; broken's web is not written"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("web/instance.env"))
            .unwrap()
            .lines()
            .next(),
        Some("TEHAS_REPO=example-org/web")
    );
    // A factory the render cannot make fails its instance, and nothing of
    // that instance is written: here, the app ID is only in the secrets.
    let dir = checkout(&["example-org"]);
    let toml = dir.join("example-org/industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, text.replace("[github]\napp_id = 2\n", "")).unwrap();
    let out = scratch.join("render-no-app");
    let checked = xtask::config_check(&dir, &scratch.join("copies-no-app"), Some(&out));
    assert!(checked.failed, "{:#?}", checked.lines);
    assert!(
        checked
            .lines
            .iter()
            .any(|l| l.starts_with("fail example-org: web: industry.toml has no [github]")),
        "{:#?}",
        checked.lines
    );
    assert!(!out.exists(), "nothing written");
}

#[test]
fn a_render_inside_the_settings_is_refused() {
    let dir = checkout(&["example-org"]);
    let inside = dir.join("example-org/rendered");
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), Some(&inside));
    assert!(
        checked.lines.is_empty(),
        "nothing read: {:#?}",
        checked.lines
    );
    let why = checked.refused.unwrap();
    assert!(why.contains("inside the settings checkout"), "{why}");
    assert!(!inside.exists());
    // A path that only leaves the checkout by its words is still inside.
    let sneaky = scratch
        .join("..")
        .join(dir.file_name().unwrap())
        .join("out");
    assert!(!sneaky.starts_with(&*dir));
    let why = xtask::config_check(&dir, &scratch.join("copies"), Some(&sneaky))
        .refused
        .unwrap();
    assert!(why.contains("inside the settings checkout"), "{why}");

    let settings_arg = dir.display().to_string();
    let (code, out) = xtask(&[
        "config-check",
        "--settings",
        &settings_arg,
        "--render",
        &inside.display().to_string(),
    ]);
    assert_eq!((code, out.as_str()), (Some(78), ""));
    assert!(!inside.exists());
    let (code, _) = xtask(&["config-check", "--settings", &settings_arg, "--render"]);
    assert_eq!(code, Some(78), "--render with no value");
    // A directory that already holds files is refused too.
    let full = scratch.join("full");
    std::fs::create_dir_all(full.join("web")).unwrap();
    let (code, _) = xtask(&[
        "config-check",
        "--settings",
        &settings_arg,
        "--render",
        &full.display().to_string(),
    ]);
    assert_eq!(code, Some(78), "not empty");

    let out_dir = scratch.join("fresh");
    let (code, out) = xtask(&[
        "config-check",
        "--settings",
        &settings_arg,
        "--render",
        &out_dir.display().to_string(),
    ]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out_dir.join("web/instance.env").is_file());
}

/// A factory with an app of its own acts as it, and trusts industry's app
/// as its millwright: the render writes a stand-in for industry's login,
/// which provision asks GitHub for and the render cannot.
#[test]
fn a_factory_with_its_own_app_is_rendered_with_a_stand_in_millwright() {
    let dir = checkout(&["example-org"]);
    let toml = dir.join("example-org/factories/web/factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[github]\napp_id = 77\nslug = \"example-web-app\"\n"),
    )
    .unwrap();
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let out = scratch.join("render");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), Some(&out));
    assert!(!checked.failed, "{:#?}", checked.lines);
    let env = std::fs::read_to_string(out.join("web/instance.env")).unwrap();
    assert!(
        env.ends_with(
            "# Set by industry: the app it acts as.\nTEHAS_GITHUB_APP_ID=77\n\
             # Set by industry: its millwright, industry's app.\n\
             TEHAS_MILLWRIGHT_APP=industry-app-stand-in[bot]\n\
             # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n"
        ),
        "{env}"
    );
}

/// The staging directory each instance is written through is gone after
/// the render, so `<out>` holds only the factories.
#[test]
fn the_render_leaves_no_staging_directory() {
    let dir = checkout(&["acme", "example-org"]);
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let out = scratch.join("render");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), Some(&out));
    assert!(!checked.failed, "{:#?}", checked.lines);
    let mut names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["acme-web", "web"]);
}

/// A factory still on a tehas below the lowest 2.0 manages fails its
/// instance with a line naming it, as the host's upgrade would refuse it:
/// it moves to that tehas under 1.0.x first (docs/upgrade-2.0.md).
#[test]
fn a_factory_below_the_lowest_tehas_fails_its_instance_by_name() {
    let dir = checkout(&["example-org"]);
    let toml = dir.join("example-org/factories/web/factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let old = text.replacen("tag = \"v2.0.0-rc.1\"", "tag = \"v1.4.1\"", 1);
    assert_ne!(old, text);
    std::fs::write(&toml, old).unwrap();
    let scratch = testing::TestDir::new("xtask-config-check-scratch");
    let checked = xtask::config_check(&dir, &scratch.join("copies"), None);
    assert!(checked.failed, "{:#?}", checked.lines);
    let line = checked
        .lines
        .iter()
        .find(|l| l.starts_with("fail example-org: "))
        .expect("a fail line");
    assert!(
        line.contains(
            "factory web's tehas v1.4.1 is below the lowest industry 2.0 manages, v2.0.0-rc.1"
        ),
        "{line}"
    );
    assert!(!checked.lines.iter().any(|l| l == "pass example-org"));
}
