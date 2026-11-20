//! init's answers and its settings phase: the checkout, the bridge from
//! `[gateway] listen`, and the secrets the settings name.

use crate::common;

use std::path::Path;

use common::{Host, Script};
use industry::host::answers::{Answers, parse};
use industry::host::layout::Layout;
use industry::host::preflight::Facts;
use industry::host::prompt::Never;
use industry::host::settings_phase::run;

fn facts() -> Facts {
    Facts {
        kernel: (6, 18),
        systemd: 257,
        cgroup2: true,
        apt: true,
        lxd: false,
        incus: Some((7, 2)),
        docker: false,
        ufw: false,
        firewalld: false,
        nets: Vec::new(),
    }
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

/// A host whose settings checkout is the example, already cloned.
fn host() -> (testing::TestDir, Layout) {
    let root = testing::TestDir::new("industry-init");
    let l = Layout::under(&root);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &l.settings(),
    );
    with_servers(&l.settings());
    (root, l)
}

/// The example's main and backup endpoints, each with a token to ask for.
fn with_servers(settings: &Path) {
    let toml = settings.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains("\nservers = []\n"));
    let text = text.replace(
        "\nservers = []\n",
        "\nservers = [\n  \
         { url = \"https://models.example.org/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" },\n  \
         { url = \"https://backup.models.example.org/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_BACKUP\" },\n]\n",
    );
    std::fs::write(toml, text).unwrap();
}

fn answers() -> Answers {
    Answers {
        settings_url: "git@github.com:acme/settings.git".to_owned(),
        settings_dir: None,
        names: None,
    }
}

fn absent_bridge(h: &Host) {
    h.answer("incus network show incusbr0", 1, "");
    h.answer("incus profile device get default eth0", 1, "");
}

#[test]
fn answers_round_trip() {
    let a = Answers {
        settings_dir: Some("industry".to_owned()),
        ..answers()
    };
    assert_eq!(parse(&a.to_toml()).unwrap(), a);
    assert_eq!(parse(&answers().to_toml()).unwrap(), answers());
}

#[test]
fn answers_refuse_unknown_keys() {
    assert!(parse("settings_url = \"x\"\ngh_token = \"ghp_x\"\n").is_err());
    assert!(
        parse("settings_dir = \"x\"\n").is_err(),
        "the URL is required"
    );
}

#[test]
fn bridge_comes_from_gateway_listen() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    let mut p = Script::default();
    p.hidden.extend(["g".into(), "m".into(), "b".into()]);
    run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    assert!(h.ran(
        "incus network create incusbr0 ipv4.address=192.0.2.1/24 ipv4.nat=true ipv6.address=none"
    ));
    assert!(h.ran("incus profile device add default eth0 nic network=incusbr0 name=eth0"));
}

#[test]
fn a_bridge_at_another_address_is_not_changed() {
    let (_root, l) = host();
    let h = Host::default();
    h.answer(
        "incus network get incusbr0 ipv4.address",
        0,
        "198.51.100.1/24\n",
    );
    let e = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap_err();
    assert!(e.contains("198.51.100.1/24"), "{e}");
    assert!(!h.ran("incus network create"));
}

#[test]
fn a_clash_with_the_host_stops_before_the_bridge() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    let mut f = facts();
    f.nets.push(industry::host::preflight::Net {
        name: "wg0".into(),
        addr: "192.0.2.0".parse().unwrap(),
        prefix: 24,
    });
    let e = run(&h, &l, &answers(), &f, &mut Never, &mut |_| {}).unwrap_err();
    assert!(e.contains("wg0"), "{e}");
    assert!(!h.ran("incus network create"));
}

#[test]
fn missing_tokens_are_asked_hidden() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    let mut p = Script::default();
    p.hidden
        .extend(["ghp_x".into(), "main-token".into(), "backup-token".into()]);
    let needs = run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    assert!(needs.secrets.is_empty() && needs.deploy_key.is_none());
    assert_eq!(p.asked_hidden.len(), 3, "{:?}", p.asked_hidden);
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    for v in [
        "INDUSTRY_GITHUB_APP_KEY=ghp_x",
        "INDUSTRY_MODEL_TOKEN_MAIN=main-token",
        "INDUSTRY_MODEL_TOKEN_BACKUP=backup-token",
    ] {
        assert!(written.contains(v), "{v} in {written}");
    }
    assert!(
        h.calls.borrow().iter().all(|c| !c.contains("main-token")),
        "no secret in argv"
    );
}

#[test]
fn present_tokens_are_not_asked_again() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\nINDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123\n",
    );
    let mut p = Script::default();
    let needs = run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    assert!(needs.secrets.is_empty());
    assert!(p.asked_hidden.is_empty());
    assert!(
        !h.ran("systemd-creds encrypt"),
        "nothing changed, nothing written"
    );
}

#[test]
fn with_industrys_own_app_its_key_is_asked_not_a_token() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_GITHUB_APP_ID=1\nINDUSTRY_GITHUB_APP_INSTALLATION=2\n\
         INDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\n\
         INDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123\n",
    );
    let mut p = Script::default();
    let needs = run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    assert_eq!(needs.secrets, ["INDUSTRY_GITHUB_APP_KEY"]);
}

#[test]
fn a_pool_with_no_servers_asks_for_no_model_token() {
    let (_root, l) = host();
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let start = text.find("\nservers = [\n").unwrap() + 1;
    let end = start + text[start..].find("\n]\n").unwrap() + 3;
    std::fs::write(
        &toml,
        format!("{}servers = []\n{}", &text[..start], &text[end..]),
    )
    .unwrap();
    let h = Host::default();
    absent_bridge(&h);
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap();
    assert_eq!(needs.secrets, ["INDUSTRY_GITHUB_APP_KEY"]);
}

#[test]
fn gateway_keys_are_generated_not_asked() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap();
    assert_eq!(
        needs.secrets,
        [
            "INDUSTRY_GITHUB_APP_KEY",
            "INDUSTRY_MODEL_TOKEN_MAIN",
            "INDUSTRY_MODEL_TOKEN_BACKUP"
        ]
    );
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let key = settings::envfile::value_of(&written, "INDUSTRY_GATEWAY_KEY_ACME_WEB").unwrap();
    assert!(
        key.len() >= 32 && key.bytes().all(|b| b.is_ascii_alphanumeric()),
        "{key}"
    );
}

#[test]
fn chat_alone_gets_millwrights_gateway_key() {
    // The chat calls the gateway with millwright's key, so the key is
    // generated for a [workshop] even with no [millwright].
    let (_root, l) = host();
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         app_id = 1\ninstallation = 2\nlogin = \"acme-chat[bot]\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
    let env = factory.join("instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_MILLWRIGHT_LOGIN=acme-chat[bot]\n");
    std::fs::write(&env, text).unwrap();
    let h = Host::default();
    absent_bridge(&h);
    run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap();
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    assert!(
        settings::envfile::value_of(&written, "INDUSTRY_GATEWAY_KEY_MILLWRIGHT").is_some(),
        "{written}"
    );
}

#[test]
fn chat_asks_for_its_apps_key_and_generates_each_mcp_key() {
    let (_root, l) = host();
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         app_id = 1\ninstallation = 2\nlogin = \"acme-chat[bot]\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
    let env = factory.join("instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_MILLWRIGHT_LOGIN=acme-chat[bot]\n");
    std::fs::write(&env, text).unwrap();
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    // The workshop acts as industry's one app: its key, and the sign-in's
    // client ID and secret, under the app's names, never the workshop's.
    for name in [
        "INDUSTRY_GITHUB_APP_KEY",
        "INDUSTRY_GITHUB_CLIENT_ID",
        "INDUSTRY_GITHUB_CLIENT_SECRET",
    ] {
        assert!(
            needs.secrets.iter().any(|s| s == name),
            "{:?}",
            needs.secrets
        );
    }
    assert!(
        !needs
            .secrets
            .iter()
            .any(|s| s.starts_with("INDUSTRY_WORKSHOP_")),
        "{:?}",
        needs.secrets
    );
    // No one makes the MCP key on the factory: industry does, and factory
    // create gives it to the factory's server.
    assert!(
        !needs
            .secrets
            .iter()
            .any(|s| s.starts_with("INDUSTRY_MCP_KEY_")),
        "{:?}",
        needs.secrets
    );
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let key = settings::envfile::value_of(&written, "INDUSTRY_MCP_KEY_ACME_WEB")
        .unwrap_or_else(|| panic!("no MCP key in {written}"));
    assert!(settings::is_mcp_key(&key), "{key}");
    assert!(
        said.iter()
            .any(|m| m == "generated INDUSTRY_MCP_KEY_ACME_WEB"),
        "{said:?}"
    );
}

#[test]
fn init_generates_the_wizard_s_key() {
    let (_root, l) = host();
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         app_id = 1\ninstallation = 2\nlogin = \"acme-chat[bot]\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nwizard = true\n\
         \n[wizard]\nlisten = \"0.0.0.0:8492\"\nurl = \"http://wizard.tehas\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
    let env = factory.join("instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_MILLWRIGHT_LOGIN=acme-chat[bot]\n");
    std::fs::write(&env, text).unwrap();
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(
        !needs.secrets.iter().any(|s| s == "INDUSTRY_WIZARD_KEY"),
        "generated, not asked: {:?}",
        needs.secrets
    );
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let key = settings::envfile::value_of(&written, "INDUSTRY_WIZARD_KEY")
        .unwrap_or_else(|| panic!("no wizard key in {written}"));
    assert!(key.len() >= industry::wizard::KEY_MIN, "{key}");
    assert!(said.iter().any(|m| m == "generated INDUSTRY_WIZARD_KEY"));
}

#[test]
fn init_generates_obeyas_key() {
    let (_root, l) = host();
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         app_id = 1\ninstallation = 2\nlogin = \"acme-chat[bot]\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nobeya = true\n\
         \n[obeya]\nlisten = \"0.0.0.0:8493\"\nurl = \"http://obeya.tehas\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
    let env = factory.join("instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_MILLWRIGHT_LOGIN=acme-chat[bot]\n");
    std::fs::write(&env, text).unwrap();
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(
        !needs.secrets.iter().any(|s| s == "INDUSTRY_OBEYA_KEY"),
        "generated, not asked: {:?}",
        needs.secrets
    );
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let key = settings::envfile::value_of(&written, "INDUSTRY_OBEYA_KEY")
        .unwrap_or_else(|| panic!("no Obeya key in {written}"));
    assert!(key.len() >= industry::wizard::KEY_MIN, "{key}");
    assert!(said.iter().any(|m| m == "generated INDUSTRY_OBEYA_KEY"));
    assert!(
        settings::envfile::value_of(&written, "INDUSTRY_WIZARD_KEY").is_none(),
        "no wizard, no wizard key: {written}"
    );
}

/// `[concierge]` for acme-web, which is in factories/, and acme-site, which
/// is not.
fn with_concierge(l: &Layout, app: &str) {
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(&format!(
        "\n[concierge]\nlisten = \"0.0.0.0:8491\"\nurl = \"https://concierge.example.org\"\n\
         address_header = \"cf-connecting-ip\"\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n\
         {app}\n\
         [concierge.factory.acme-web]\nrepo = \"example-org/acme-web\"\n\
         dashboard = \"https://acme-web.example.org\"\n\
         mcp_url = \"https://acme-web.example.org/mcp\"\n\n\
         [concierge.factory.acme-site]\nrepo = \"acme/site\"\n\
         dashboard = \"https://acme.example.org\"\nmcp_url = \"https://acme.example.org/mcp\"\n",
    ));
    std::fs::write(&toml, text).unwrap();
    let env = dir.join("factories/acme-web/instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_DOMAIN=acme-web.example.org\n");
    std::fs::write(&env, text).unwrap();
}

#[test]
fn init_generates_concierge_keys() {
    let (_root, l) = host();
    with_concierge(&l, "");
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(
        !needs.secrets.iter().any(|s| s.contains("CONCIERGE")),
        "keys are generated, not asked: {:?}",
        needs.secrets
    );
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    for name in [
        "INDUSTRY_GATEWAY_KEY_CONCIERGE",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB",
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_SITE",
    ] {
        let key = settings::envfile::value_of(&written, name)
            .unwrap_or_else(|| panic!("no {name} in {written}"));
        assert!(settings::is_mcp_key(&key), "{key}");
        assert!(
            key.len() >= settings::GATEWAY_KEY_MIN,
            "{name} is too short"
        );
        assert!(said.iter().any(|m| *m == format!("generated {name}")));
    }
}

#[test]
fn init_never_asks_the_concierge_an_app_key() {
    // The concierge acts as the industry's app: its old settings are ignored.
    let (_root, l) = host();
    with_concierge(
        &l,
        "app_id = 1\ninstallation = 2\nlogin = \"acme-concierge[bot]\"\n",
    );
    let h = Host::default();
    absent_bridge(&h);
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap();
    assert!(
        !needs
            .secrets
            .iter()
            .any(|s| s == "INDUSTRY_CONCIERGE_APP_KEY"),
        "{:?}",
        needs.secrets
    );
}

#[test]
fn preseed_without_clone_waits() {
    let (_root, l) = host();
    std::fs::remove_dir_all(l.settings()).unwrap();
    let h = Host::default();
    h.answer("test -d", 1, "");
    h.answer("test -e", 1, "");
    h.answer_containing(" ls-remote ", 128, "");
    h.answer("cat ", 0, "ssh-ed25519 AAAAexample industry-settings\n");
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap();
    assert_eq!(
        needs.deploy_key.as_deref(),
        Some("ssh-ed25519 AAAAexample industry-settings")
    );
    assert!(h.ran("runuser -u industry -- ssh-keygen -q -t ed25519"));
    assert!(!h.calls.borrow().iter().any(|c| c.contains(" clone ")));
}

#[test]
fn the_clone_uses_the_deploy_key_and_keeps_it() {
    let (_root, l) = host();
    std::fs::remove_dir_all(l.settings()).unwrap();
    let h = Host::default();
    h.answer("test -d", 1, "");
    let mut p = Script::default();
    let e = run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {});
    // The fake clone makes no files, so the settings do not load.
    assert!(e.is_err());
    let clone = h
        .calls
        .borrow()
        .iter()
        .find(|c| c.contains(" clone "))
        .cloned()
        .unwrap();
    assert!(
        clone.contains("--config core.sshCommand=ssh -i "),
        "{clone}"
    );
    assert!(clone.contains("IdentitiesOnly=yes"), "{clone}");
    assert!(
        clone.contains("BatchMode=yes"),
        "ssh never asks for a password: {clone}"
    );
}

#[test]
fn a_repository_without_a_deploy_key_that_does_not_answer_says_why() {
    let (_root, l) = host();
    std::fs::remove_dir_all(l.settings()).unwrap();
    let h = Host::default();
    h.answer("test -d", 1, "");
    h.answer_containing(" ls-remote ", 128, "");
    let a = Answers {
        settings_url: "file:///srv/settings.git".to_owned(),
        settings_dir: None,
        names: None,
    };
    let e = run(&h, &l, &a, &facts(), &mut Script::default(), &mut |_| {}).unwrap_err();
    assert!(
        e.contains("file:///srv/settings.git does not answer"),
        "{e}"
    );
    assert!(!h.ran("cat "), "no deploy key to show");
}

#[test]
fn answers_take_a_names_suffix_that_is_a_dns_label() {
    let a = parse("settings_url = \"x\"\nnames = \"tehas\"\n").unwrap();
    assert_eq!(a.names.as_deref(), Some("tehas"));
    assert_eq!(parse(&a.to_toml()).unwrap(), a);
    assert!(parse("settings_url = \"x\"\nnames = \"Not A Label\"\n").is_err());
}

#[test]
fn with_names_the_bridge_answers_the_suffix() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    let a = Answers {
        names: Some("tehas".to_owned()),
        ..answers()
    };
    let mut p = Script::default();
    p.hidden.extend(["g".into(), "m".into(), "b".into()]);
    run(&h, &l, &a, &facts(), &mut p, &mut |_| {}).unwrap();
    assert!(h.ran("incus network create incusbr0 ipv4.address=192.0.2.1/24 ipv4.nat=true ipv6.address=none raw.dnsmasq=address=/tehas/192.0.2.1\nlocal=/tehas/"));
}

#[test]
fn names_added_later_are_set_on_the_bridge() {
    let (_root, l) = host();
    let h = Host::default();
    h.answer(
        "incus network get incusbr0 ipv4.address",
        0,
        "192.0.2.1/24\n",
    );
    h.answer("incus network get incusbr0 raw.dnsmasq", 0, "\n");
    let a = Answers {
        names: Some("tehas".to_owned()),
        ..answers()
    };
    run(&h, &l, &a, &facts(), &mut Never, &mut |_| {}).unwrap();
    assert!(
        h.ran("incus network set incusbr0 raw.dnsmasq=address=/tehas/192.0.2.1\nlocal=/tehas/")
    );
    let h = Host::default();
    h.answer(
        "incus network get incusbr0 ipv4.address",
        0,
        "192.0.2.1/24\n",
    );
    h.answer(
        "incus network get incusbr0 raw.dnsmasq",
        0,
        "address=/tehas/192.0.2.1\nlocal=/tehas/\n",
    );
    run(&h, &l, &a, &facts(), &mut Never, &mut |_| {}).unwrap();
    assert!(!h.ran("incus network set"), "already right");
    // A bridge from before the zone was local gets the new value.
    let h = Host::default();
    h.answer(
        "incus network get incusbr0 ipv4.address",
        0,
        "192.0.2.1/24\n",
    );
    h.answer(
        "incus network get incusbr0 raw.dnsmasq",
        0,
        "address=/tehas/192.0.2.1\n",
    );
    run(&h, &l, &a, &facts(), &mut Never, &mut |_| {}).unwrap();
    assert!(
        h.ran("incus network set incusbr0 raw.dnsmasq=address=/tehas/192.0.2.1\nlocal=/tehas/")
    );
}

/// `[workshop]` for acme-web, as `chat_asks_for_its_apps_key_and_generates_each_mcp_key` sets it.
fn with_workshop(l: &Layout) {
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         app_id = 1\ninstallation = 2\nlogin = \"acme-chat[bot]\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
    let env = factory.join("instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_MILLWRIGHT_LOGIN=acme-chat[bot]\n");
    std::fs::write(&env, text).unwrap();
}

#[test]
fn init_moves_the_workshops_app_secrets_from_their_foreman_names() {
    let (_root, l) = host();
    with_workshop(&l);
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_FOREMAN_APP_KEY=key\nINDUSTRY_FOREMAN_CLIENT_ID=id\n\
         INDUSTRY_FOREMAN_CLIENT_SECRET=secret\n",
    );
    let mut said = Vec::new();
    let mut p = Script::default();
    run(&h, &l, &answers(), &facts(), &mut p, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    for (old, new, value) in [
        (
            "INDUSTRY_FOREMAN_APP_KEY",
            "INDUSTRY_WORKSHOP_APP_KEY",
            "key",
        ),
        (
            "INDUSTRY_FOREMAN_CLIENT_ID",
            "INDUSTRY_WORKSHOP_CLIENT_ID",
            "id",
        ),
        (
            "INDUSTRY_FOREMAN_CLIENT_SECRET",
            "INDUSTRY_WORKSHOP_CLIENT_SECRET",
            "secret",
        ),
    ] {
        assert_eq!(
            settings::envfile::value_of(&written, new).as_deref(),
            Some(value),
            "{written}"
        );
        assert!(
            settings::envfile::value_of(&written, old).is_none(),
            "{written}"
        );
        assert!(
            said.iter()
                .any(|m| m == &format!("{old} is now {new}: moved")),
            "{said:?}"
        );
        assert!(!p.asked_hidden.iter().any(|a| a == new), "{new} was asked");
    }
}

#[test]
fn init_leaves_a_workshop_secret_under_both_names_differing_to_a_person() {
    let (_root, l) = host();
    with_workshop(&l);
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_FOREMAN_APP_KEY=key\nINDUSTRY_WORKSHOP_CLIENT_ID=new\n\
         INDUSTRY_FOREMAN_CLIENT_ID=old\n",
    );
    let e = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap_err();
    assert!(
        e.contains("INDUSTRY_WORKSHOP_CLIENT_ID and INDUSTRY_FOREMAN_CLIENT_ID"),
        "{e}"
    );
    assert!(!h.ran("systemd-creds encrypt"), "nothing is written");
}

#[test]
fn init_refuses_a_workshop_secret_under_its_chat_era_name() {
    let (_root, l) = host();
    with_workshop(&l);
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_CHAT_APP_KEY=key\n",
    );
    let e = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap_err();
    assert!(e.contains("INDUSTRY_CHAT_APP_KEY"), "{e}");
    assert!(e.contains("upgrade to v0.13.1 first"), "{e}");
    assert!(!h.ran("systemd-creds encrypt"), "nothing is written");
}
