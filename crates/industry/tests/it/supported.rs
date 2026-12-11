//! The lowest tehas release industry supports, v2.0.0-rc.1: industry 2.x
//! manages tehas 2.x only. `industry settings check` refuses a factory whose tag is
//! older, and names the version; `factory create` and `factory upgrade`
//! refuse it with 78 before they touch a machine.

use std::path::Path;
use std::process::Command;

use testing::TestDir;

fn example_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example")
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn check(repo: &Path) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["settings", "check", "--repo"])
        .arg(repo)
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

#[test]
fn settings_check_refuses_a_factory_below_the_lowest_release() {
    let d = TestDir::new("industry-supported");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let (code, said) = check(&repo);
    assert_eq!(code, Some(0), "{said}");

    let toml = repo.join("factories/acme-web/factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let old = text.replacen(
        &format!("tag = \"{}\"", factory_api::LOWEST),
        "tag = \"v0.24.9\"",
        1,
    );
    assert_ne!(old, text, "the example names the lowest release");
    std::fs::write(&toml, old).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(78), "{said}");
    assert!(said.contains("v0.24.9"), "{said}");
    assert!(said.contains(factory_api::LOWEST), "{said}");
    assert!(!said.contains("the settings are good"), "{said}");
}

#[test]
fn settings_check_refuses_a_setting_the_pulled_rules_require_and_the_factory_leaves_out() {
    let d = TestDir::new("industry-required");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let env = repo.join("factories/acme-web/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    let without: String = text
        .lines()
        .filter(|l| !l.starts_with("TEHAS_ALLOWED_LABELERS="))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_ne!(without, text, "the example sets the labelers");
    std::fs::write(&env, without).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(78), "{said}");
    // The release named is the pulled one, so a pull does not change this:
    // a tag, or the commit of tehas's branch the 2.0 branch vendors.
    let at = "factories/acme-web/instance.env: TEHAS_ALLOWED_LABELERS is not set; tehas ";
    assert!(
        said.contains(&format!("{at}v")) || said.contains(&format!("{at}commit ")),
        "{said}"
    );
    assert!(said.contains(" requires it"), "{said}");
    assert!(!said.contains("the settings are good"), "{said}");
}

#[test]
fn settings_check_leaves_each_value_to_the_factorys_own_release() {
    let d = TestDir::new("industry-shapes");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let env = repo.join("factories/acme-web/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    let odd = text.replace("TEHAS_REPO=example-org/acme-web", "TEHAS_REPO=acme-web");
    assert_ne!(odd, text, "the example sets the repository");
    std::fs::write(&env, odd).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(0), "factory create's console refuses it: {said}");
}

/// `settings check --secrets DIR` reads each tokens file through the secrets
/// file's grammar and lists every refused line of every file, not the first,
/// before any command meets them (78).
#[test]
fn settings_check_lists_every_refused_secrets_line() {
    use std::os::unix::fs::PermissionsExt;
    let d = TestDir::new("industry-secrets-check");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let secrets = d.path().join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    let write = |file: &str, text: &str| {
        let p = secrets.join(file);
        std::fs::write(&p, text).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    write("industry.env", "GH2=x\nexport\tA=1\n");
    let run = || {
        let out = Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["settings", "check", "--repo"])
            .arg(&repo)
            .arg("--secrets")
            .arg(&secrets)
            .output()
            .unwrap();
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.code(), said)
    };
    let (code, said) = run();
    assert_eq!(code, Some(0), "{said}");

    write("industry.env", "GH2=x\nA =s3cr3t\nB=two s3cr3t\n");
    write("acme-web.env", "C=\"$s3cr3t\"\n");
    let (code, said) = run();
    assert_eq!(code, Some(78), "{said}");
    for want in [
        "industry.env: line 2: ",
        "industry.env: line 3: B: ",
        "acme-web.env: line 1: C: ",
    ] {
        assert!(said.contains(want), "{want:?} in {said}");
    }
    assert!(!said.contains("s3cr3t"), "no value is said: {said}");

    // Millwright's layer is read over the shared one, so it is checked too;
    // a file the commands would refuse is said, never passed over.
    write("industry.env", "GH2=x\n");
    write("acme-web.env", "C=1\n");
    write("millwright.env", "D=a s3cr3t\n");
    std::fs::set_permissions(
        secrets.join("acme-web.env"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let (code, said) = run();
    assert_eq!(code, Some(78), "{said}");
    for want in [
        "millwright.env: line 1: D: ",
        "acme-web.env: readable by others",
    ] {
        assert!(said.contains(want), "{want:?} in {said}");
    }
    assert!(!said.contains("s3cr3t"), "no value is said: {said}");

    std::fs::remove_dir_all(&secrets).unwrap();
    let (code, said) = run();
    assert_eq!(
        code,
        Some(78),
        "a missing directory is not vouched for: {said}"
    );
}

/// A URL that would send a key over plain http off the network stops the
/// check with 78, and every one is listed with its fix (#1080, #1179).
#[test]
fn settings_check_refuses_a_key_sent_over_plain_http_off_the_network() {
    let d = TestDir::new("industry-key-hosts");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let public = text.replacen(
        "url = \"http://192.0.2.1:8480\"",
        "url = \"http://8.8.8.8:8480\"",
        1,
    );
    assert_ne!(public, text, "the example names the gateway's URL");
    let public = public.replacen(
        "servers = []",
        "servers = [{ url = \"http://models.example.org/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" }]",
        1,
    );
    std::fs::write(&toml, public).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(78), "{said}");
    assert!(said.contains("industry.toml: gateway url"), "{said}");
    assert!(said.contains("industry.toml: pool main: server"), "{said}");
    assert!(said.contains("use https"), "{said}");
    assert!(!said.contains("the settings are good"), "{said}");
}

/// `factory create` and `factory upgrade --tag` of a tag below the range exit
/// 78 with the fix named. `PATH` is empty, so a command that reached for a
/// machine would fail some other way.
#[test]
fn factory_create_and_upgrade_refuse_a_tag_below_the_lowest_release_with_78() {
    let d = TestDir::new("industry-supported-factory");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    // The vendored kit opens the adapter upstream, so an upgrade is asked
    // for the upstream before its tag is read: the copy names the
    // gateway's adapter listener, with the certificate of the settings
    // tests copied into the tree for the load to read its pins.
    let settings = repo.join("industry.toml");
    let cert = repo.join("adapter-cert.pem");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/adapter-upstream/current.pem"),
        &cert,
    )
    .unwrap();
    let text = std::fs::read_to_string(&settings).unwrap();
    std::fs::write(
        &settings,
        text.replace(
            "url = \"http://192.0.2.1:8480\"\n",
            &format!(
                "url = \"http://192.0.2.1:8480\"\nadapter_listen = \"192.0.2.1:8481\"\n\
                 adapter_name = \"gw.example.org\"\nadapter_cert = \"{}\"\n\
                 adapter_cert_key = \"/etc/industry/adapter/key.pem\"\n",
                cert.display()
            ),
        ),
    )
    .unwrap();
    let toml = repo.join("factories/acme-web/factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let old = text.replacen(
        &format!("tag = \"{}\"", factory_api::LOWEST),
        "tag = \"v0.37.0\"",
        1,
    );
    assert_ne!(old, text, "the example names the lowest release");
    std::fs::write(&toml, &old).unwrap();
    let secrets = d.path().join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(["factory"])
            .args(args)
            .arg("--repo")
            .arg(&repo)
            .arg("--secrets")
            .arg(&secrets)
            .env("PATH", "")
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, said) = run(&["create", "acme-web"]);
    assert_eq!(code, Some(78), "{said}");
    assert!(
        said.contains("tehas v0.37.0 is older than v2.0.0-rc.1")
            && said.contains("set the factory's tag to v2.0.0-rc.1 or later"),
        "{said}"
    );

    std::fs::write(&toml, &text).unwrap();
    let (code, said) = run(&["upgrade", "acme-web", "--tag", "v1.99.0"]);
    assert_eq!(code, Some(78), "{said}");
    assert!(
        said.contains("tehas v1.99.0 is older than v2.0.0-rc.1"),
        "{said}"
    );
    assert_eq!(
        std::fs::read_to_string(&toml).unwrap(),
        text,
        "factory.toml is not bumped"
    );
}

#[test]
fn settings_check_passes_a_1_0_tree_that_holds_keys_2_0_ignores() {
    // A 1.0.x release upgrading to this one asks this check of its settings,
    // and runs no rewrite: then the new release loads the tree as it is. So a
    // key 1.0 accepted and 2.0 removes passes with its note, and the raw
    // tree loads too.
    let d = TestDir::new("industry-check-ignored");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let toml = repo.join("industry.toml");
    let text = format!(
        "{}\n[disk]\npause_above = 92\n\n[mcp]\nlisten = \"127.0.0.1:8492\"\n\n[[app]]\nname = \"billing\"\n",
        std::fs::read_to_string(&toml).unwrap()
    );
    std::fs::write(&toml, &text).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(0), "{said}");
    for key in ["[mcp]", "[[app]]", "[disk] pause_above"] {
        assert!(
            said.contains(&format!("industry.toml: {key} is ignored, ")),
            "{key}: {said}"
        );
    }
    assert!(!said.contains("industry upgrade rewrites"), "{said}");
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), text, "only read");
    let raw = settings::load(&repo).unwrap_or_else(|p| panic!("{p}"));
    let ignored = raw.notes.iter().filter(|n| n.contains(" is ignored, "));
    assert_eq!(ignored.count(), 3, "{:#?}", raw.notes);
}

/// 2.0's names for Obeya's settings are read no more (#2263): the check
/// refuses a tree that holds `[obeya]` or `[workshop] obeya` with 78, one
/// sentence each that says what to write, and changes nothing. This is
/// the check `industry upgrade` asks of the new release before it swaps
/// anything.
#[test]
fn settings_check_refuses_2_0_s_obeya_names_with_78() {
    let d = TestDir::new("industry-check-obeya-2-0");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = format!(
        "{text}\n[obeya]\nlisten = \"0.0.0.0:8493\"\nurl = \"http://obeya.tehas\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n"
    );
    std::fs::write(&toml, &text).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(78), "{said}");
    assert!(
        said.contains(
            "industry.toml: [obeya] is not read since 2.1: write it as [annex.obeya]; \
             a host on 2.0 takes Obeya out before the upgrade \
             (deploy/README.md, \"Obeya from 2.0\")"
        ),
        "{said}"
    );
    assert!(!said.contains("the settings are good"), "{said}");
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), text, "only read");

    let factory = repo.join("factories/acme-web/factory.toml");
    std::fs::write(&toml, text.split("\n[obeya]").next().unwrap()).unwrap();
    let own = std::fs::read_to_string(&factory).unwrap();
    std::fs::write(&factory, format!("{own}\n[workshop]\nobeya = true\n")).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(78), "{said}");
    assert!(
        said.contains(
            "factories/acme-web/factory.toml: [workshop] obeya is not read since 2.1: \
             where it was true, write annexes = [\"obeya\"]; where it was false, write \
             annexes = [], as without a list the factory takes industry.toml's; a host on \
             2.0 takes it out before the upgrade (deploy/README.md, \"Obeya from 2.0\")"
        ),
        "{said}"
    );
}

/// tehas's repository was renamed. `settings check` refuses a backend that
/// names the old name with 78, and the line names the new one; the new name
/// written out passes.
#[test]
fn settings_check_refuses_tehas_s_old_repository_name() {
    let d = TestDir::new("industry-renamed");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let with = |name: &str| {
        let named = text.replacen(
            "user = \"tehas\"\n",
            &format!("user = \"tehas\"\nrelease_repo = {name:?}\n"),
            1,
        );
        assert_ne!(named, text, "the example's backend names its user");
        std::fs::write(&toml, named).unwrap();
        check(&repo)
    };
    // The new name without its suffix, so no test writes the old one.
    let old = settings::RELEASE_REPO_DEFAULT
        .strip_suffix("-factory")
        .expect("the new name");
    let (code, said) = with(old);
    assert_eq!(code, Some(78), "{said}");
    assert!(
        said.contains(&format!(
            "backend release_repo {old:?} is tehas's old name; it is \"tehas-app/tehas-factory\" now"
        )),
        "{said}"
    );
    assert!(!said.contains("the settings are good"), "{said}");
    let (code, said) = with("tehas-app/tehas-factory");
    assert_eq!(code, Some(0), "{said}");
}

/// No Obeya release starts with `memory = "vipune"` yet (#2479), so the
/// check refuses it with 78, one sentence that says vipune waits on an
/// Obeya that builds it. `memory = "local"` passes. This is the check
/// `industry upgrade` asks of the new release before it swaps anything.
#[test]
fn settings_check_refuses_obeyas_vipune_memory() {
    let d = TestDir::new("industry-check-vipune");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    std::fs::write(
        repo.join("factories/acme-web/millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    let with = |memory: &str| {
        format!(
            "{text}\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
             annexes = [\"obeya\"]\n\n[annex.obeya]\nurl = \"http://obeya.tehas\"\n\
             listen = \"0.0.0.0:8493\"\n\n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\n\
             pool = \"main\"\nmemory = \"{memory}\"\n"
        )
    };
    std::fs::write(&toml, with("local")).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(0), "{said}");

    std::fs::write(&toml, with("vipune")).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(78), "{said}");
    let sentence = "industry.toml: [annex.obeya.plant] memory \"vipune\" is refused: no \
        Obeya release starts with it yet, and vipune waits on an Obeya that builds it \
        (tehas-app/tehas-annex-obeya#571); set memory = \"local\" or leave it out";
    assert!(said.contains(sentence), "{said}");
    assert_eq!(said.matches("vipune waits").count(), 1, "{said}");
    assert!(!said.contains("the settings are good"), "{said}");
}

/// `settings check` says the upstream a factory is given for the gateway's
/// adapter listener, its name and port and the pins of the current and
/// the next certificate, as the two lines of instance.env (#1773).
#[test]
fn settings_check_says_the_adapter_upstream_a_factory_pins() {
    let d = TestDir::new("industry-adapter-upstream");
    let repo = d.path().join("settings");
    copy_tree(&example_dir(), &repo);
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../settings/tests/fixtures/adapter-upstream");
    let spki = |name: &str| {
        std::fs::read_to_string(fixtures.join(format!("{name}.spki")))
            .unwrap()
            .trim()
            .to_owned()
    };
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let url = "url = \"http://192.0.2.1:8480\"\n";
    assert!(text.contains(url), "the example has a gateway");
    let keys = format!(
        "{url}adapter_listen = \"192.0.2.1:8481\"\nadapter_name = \"gw.example.org\"\nadapter_cert = \"{}\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\nadapter_cert_next = \"{}\"\n",
        fixtures.join("current.pem").display(),
        fixtures.join("next.pem").display()
    );
    std::fs::write(&toml, text.replacen(url, &keys, 1)).unwrap();
    let (code, said) = check(&repo);
    assert_eq!(code, Some(0), "{said}");
    let line = format!(
        "a factory reaches the adapter listener with TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481 and TEHAS_ADAPTER_UPSTREAM_SPKI={} {}",
        spki("current"),
        spki("next")
    );
    assert!(
        said.lines()
            .any(|l| l.strip_prefix("industry: ") == Some(line.as_str())),
        "{said}"
    );
    assert!(said.contains("the settings are good"), "{said}");
}
