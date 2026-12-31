//! init's answers and its settings phase: the checkout, the bridge from
//! `[gateway] listen`, and the secrets the settings name.

use crate::common;

use std::path::Path;

use common::{Host, Script};
use industry_host::Never;
use industry_host::preflight::Facts;
use industry_host::settings_phase_run as run;
use provision::layout::Layout;
use provision::layout::{Answers, parse};
use provision::{Bridge, BridgeSpec, Call, NameSuffix, Op, Times, times_out};

pub fn facts() -> Facts {
    Facts {
        kernel: (6, 18),
        systemd: 257,
        cgroup2: true,
        apt: true,
        lxd: false,
        incus: Some((7, 7)),
        docker: false,
        ufw: false,
        firewalld: false,
        nets: Vec::new(),
        project: None,
    }
}

use testing::copy_tree as copy;

/// A host whose settings checkout is the example, already cloned.
pub fn host() -> (testing::TestDir, Layout) {
    let root = testing::TestDir::new("industry-init");
    let l = Layout::under(&root);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &l.settings(),
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&l.settings(), settings::adapter_cert_set);
    with_servers(&l.settings());
    (root, l)
}

/// The example's main and backup endpoints, each with a token to ask for.
pub fn with_servers(settings: &Path) {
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

pub fn answers() -> Answers {
    Answers {
        settings_url: "git@github.com:acme/settings.git".to_owned(),
        settings_dir: None,
        names: None,
    }
}

/// A host with Incus and its storage, and no bridge yet: the default
/// profile is on no network.
fn absent_bridge(h: &Host) {
    h.incus(true, false).with_bridge(None);
}

fn at() -> std::net::Ipv4Addr {
    "192.0.2.1".parse().unwrap()
}

fn tehas() -> NameSuffix {
    NameSuffix::new("tehas").unwrap()
}

/// The bridge made at the example's address, with `names`.
fn made(names: Option<NameSuffix>) -> Call {
    Call::CreateBridge(BridgeSpec {
        at: at(),
        prefix: 24,
        names,
    })
}

fn made_none(h: &Host) -> bool {
    h.port().never(|c| matches!(c, Call::CreateBridge(_)))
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
    let calls = h.port().calls();
    assert!(calls.contains(&made(None)), "{calls:?}");
    assert!(calls.contains(&Call::AttachProfile), "{calls:?}");
}

#[test]
fn a_bridge_at_another_address_is_not_changed() {
    let (_root, l) = host();
    let h = Host::default();
    h.port()
        .with_bridge(Some(Bridge::At("198.51.100.1".parse().unwrap(), 24)));
    let e = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap_err();
    assert_eq!(
        e,
        "incusbr0 is at 198.51.100.1/24, the settings want 192.0.2.1/24; init does not change a bridge"
    );
    assert!(made_none(&h));
}

/// The bridge's address as the host says it, when it is no IPv4 one.
#[test]
fn a_bridge_with_no_ipv4_address_is_not_changed() {
    let (_root, l) = host();
    let h = Host::default();
    h.port().with_bridge(Some(Bridge::Other("none".to_owned())));
    let e = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap_err();
    assert_eq!(
        e,
        "incusbr0 is at none, the settings want 192.0.2.1/24; init does not change a bridge"
    );
}

/// What the bridge's steps say, and each one's failure, in init's words at
/// b76a24f5: what init says in front, then the port's fault.
#[test]
fn the_bridge_s_steps_say_and_fail_in_init_s_words() {
    let named = Answers {
        names: Some("tehas".to_owned()),
        ..answers()
    };
    let fails = |a: &Answers, arm: &dyn Fn(&Host)| {
        let (_root, l) = host();
        let h = Host::default();
        arm(&h);
        let mut p = Script::default();
        p.hidden.extend(["g".into(), "m".into(), "b".into()]);
        let mut said = Vec::new();
        let e = run(&h, &l, a, &facts(), &mut p, &mut |s: &str| {
            said.push(s.to_owned())
        })
        .err();
        (e, said)
    };
    let failing = |op| move |h: &Host| _ = h.port().fail(op, Times::Always, times_out(op));
    for (a, op, want) in [
        (&answers(), Op::Bridge, "the bridge"),
        (&named, Op::BridgeNames, "the bridge's names"),
        (&named, Op::SetBridgeNames, "the bridge's names"),
        (
            &answers(),
            Op::AttachProfile,
            "the default profile's network",
        ),
    ] {
        let (e, _) = fails(a, &|h: &Host| {
            h.incus(true, false);
            failing(op)(h);
        });
        assert_eq!(
            e,
            Some(format!("{want}: incus: no answer in 25s")),
            "{op:?}"
        );
    }
    let (e, _) = fails(&answers(), &|h: &Host| {
        absent_bridge(h);
        failing(Op::CreateBridge)(h);
    });
    assert_eq!(e.as_deref(), Some("the bridge: incus: no answer in 25s"));

    let (e, said) = fails(&named, &|_: &Host| {});
    assert_eq!(e, None);
    assert_eq!(
        said[1..3],
        [
            "the bridge: already there",
            "the bridge answers the factories' names"
        ],
        "{said:?}"
    );
    let (e, said) = fails(&named, &absent_bridge);
    assert_eq!(e, None);
    assert_eq!(
        said[1], "made the bridge incusbr0 at 192.0.2.1/24",
        "{said:?}"
    );
}

#[test]
fn a_clash_with_the_host_stops_before_the_bridge() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    let mut f = facts();
    f.nets.push(industry_host::preflight::Net {
        name: "wg0".into(),
        addr: "192.0.2.0".parse().unwrap(),
        prefix: 24,
    });
    let e = run(&h, &l, &answers(), &f, &mut Never, &mut |_| {}).unwrap_err();
    assert!(e.contains("wg0"), "{e}");
    assert!(made_none(&h));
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
    // The fresh host is asked for the key's new spelling alone, and its
    // answer stands under it: no old name enters the layer.
    for v in [
        "INDUSTRY_ADAPTER_APP_KEY=ghp_x",
        "INDUSTRY_MODEL_TOKEN_MAIN=main-token",
        "INDUSTRY_MODEL_TOKEN_BACKUP=backup-token",
    ] {
        assert!(written.contains(v), "{v} in {written}");
    }
    assert!(
        !written.contains("INDUSTRY_GITHUB_APP_KEY"),
        "no old name in the fresh layer: {written}"
    );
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
        "INDUSTRY_GITHUB_APP_ID=1\n\
         INDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\n\
         INDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123\n",
    );
    let mut p = Script::default();
    let needs = run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    // A host with neither spelling of the key's pair is a fresh one: the
    // ask names the new spelling alone.
    assert_eq!(needs.secrets, ["INDUSTRY_ADAPTER_APP_KEY"]);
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
    // The fresh host is asked for the new spelling alone.
    assert_eq!(needs.secrets, ["INDUSTRY_ADAPTER_APP_KEY"]);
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
            "INDUSTRY_ADAPTER_APP_KEY",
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
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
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
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    // The workshop acts as industry's one app: its key, and the sign-in's
    // client ID and secret, under the app's names, never the workshop's.
    // A host with neither spelling of these pairs is a fresh one: the ask
    // names the new spellings alone.
    for name in [
        "INDUSTRY_ADAPTER_APP_KEY",
        "INDUSTRY_ADAPTER_CLIENT_ID",
        "INDUSTRY_ADAPTER_CLIENT_SECRET",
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

/// The sign-in client set under the new spellings of its owner-held pairs
/// needs no asking: either spelling of a pair speaks.
#[test]
fn the_sign_in_client_under_the_new_spellings_is_not_asked_again() {
    let (_root, l) = host();
    with_workshop(&l);
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_GITHUB_APP_KEY=a\n\
         INDUSTRY_ADAPTER_CLIENT_ID=id-1\nINDUSTRY_ADAPTER_CLIENT_SECRET=secret-1\n\
         INDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\n\
         INDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123\n",
    );
    let mut p = Script::default();
    let needs = run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    assert!(needs.secrets.is_empty(), "{:?}", needs.secrets);
    assert!(p.asked_hidden.is_empty(), "{:?}", p.asked_hidden);
}

/// The law of the fresh host: with neither spelling of an owner-held pair
/// set, the question and the refusal name the new one alone; where the
/// old one stands it goes on as it is, unasked.
#[test]
fn a_fresh_host_is_asked_for_the_new_names_alone() {
    let (_root, l) = host();
    with_workshop(&l);
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_GITHUB_APP_ID=1\n\
         INDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\n\
         INDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123\n",
    );
    let mut p = Script::default();
    p.hidden
        .extend(["k-1".to_owned(), "id-1".to_owned(), "secret-1".to_owned()]);
    let needs = run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    assert!(needs.secrets.is_empty(), "{:?}", needs.secrets);
    assert_eq!(
        p.asked_hidden,
        [
            "INDUSTRY_ADAPTER_APP_KEY",
            "INDUSTRY_ADAPTER_CLIENT_ID",
            "INDUSTRY_ADAPTER_CLIENT_SECRET",
        ]
    );
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    for (name, value) in [
        (settings::ADAPTER_APP_KEY, "k-1"),
        (settings::ADAPTER_CLIENT_ID, "id-1"),
        (settings::ADAPTER_CLIENT_SECRET, "secret-1"),
    ] {
        assert_eq!(
            settings::envfile::value_of(&written, name).as_deref(),
            Some(value),
            "the answer stands under the new name {name}: {written}"
        );
    }
    for name in [
        "INDUSTRY_GITHUB_APP_KEY",
        "INDUSTRY_GITHUB_CLIENT_ID",
        "INDUSTRY_GITHUB_CLIENT_SECRET",
    ] {
        assert!(
            settings::envfile::value_of(&written, name).is_none(),
            "no answer stands under the old name {name}: {written}"
        );
    }
}

/// Settings with Obeya in 2.1's names: its entry, its plant table and
/// the workshop's annex list.
pub fn obeya_in_2_1_names(l: &Layout) {
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nannexes = [\"obeya\"]\n\
         \n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    std::fs::write(dir.join("factories/acme-web/millwright.env"), "").unwrap();
}

/// The settings' part of an `init` on `l`.
pub fn init(h: &Host, l: &Layout, a: &Answers, say: &mut dyn FnMut(&str)) {
    absent_bridge(h);
    run(h, l, a, &facts(), &mut Never, &mut |m| say(m)).unwrap();
}

#[test]
fn init_generates_obeyas_key() {
    // #2263 part 2: the key Obeya and the workshop share is the annex's
    // variable, INDUSTRY_ANNEX_OBEYA_KEY; 2.0's is generated no more.
    let (_root, l) = host();
    obeya_in_2_1_names(&l);
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(
        !needs.secrets.iter().any(|s| s.contains("OBEYA")),
        "generated, not asked: {:?}",
        needs.secrets
    );
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let key = settings::envfile::value_of(&written, "INDUSTRY_ANNEX_OBEYA_KEY")
        .unwrap_or_else(|| panic!("no Obeya key in {written}"));
    assert!(key.len() >= settings::GATEWAY_KEY_MIN, "{key}");
    assert!(
        said.iter()
            .any(|m| m == "generated INDUSTRY_ANNEX_OBEYA_KEY")
    );
    assert!(
        settings::envfile::value_of(&written, "INDUSTRY_OBEYA_KEY").is_none(),
        "2.0's variable is not generated: {written}"
    );
}

#[test]
fn a_second_init_generates_the_annex_key_and_leaves_the_2_0_line() {
    // A second init on a host that came from 2.0 by the guide ("Obeya
    // from 2.0"), which holds 2.0's INDUSTRY_OBEYA_KEY in its shared
    // layer: the init on 2.1 generates the annex's key and says so, and
    // leaves 2.0's line as it was. The guide's last step unsets it by
    // hand.
    let (_root, l) = host();
    obeya_in_2_1_names(&l);
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\n\
         INDUSTRY_OBEYA_KEY=legacy-0123456789abcdef0123456789abcdef\n",
    );
    let mut said = Vec::new();
    run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let key = settings::envfile::value_of(&written, "INDUSTRY_ANNEX_OBEYA_KEY")
        .unwrap_or_else(|| panic!("no annex key in {written}"));
    assert_ne!(key, "legacy-0123456789abcdef0123456789abcdef", "a new key");
    assert!(
        said.iter()
            .any(|m| m == "generated INDUSTRY_ANNEX_OBEYA_KEY"),
        "{said:?}"
    );
    assert_eq!(
        settings::envfile::value_of(&written, "INDUSTRY_OBEYA_KEY").as_deref(),
        Some("legacy-0123456789abcdef0123456789abcdef"),
        "2.0's line is left: {written}"
    );
}

/// With `[sandbox]`, init generates the key the people's kept refresh
/// tokens are sealed with (#1846): 32 random bytes as hex, in industry's
/// secrets, which only root reads. A second init keeps it, since a new key
/// would open none of the tokens kept.
#[test]
fn init_generates_the_sandbox_tokens_key_with_sandbox() {
    let (_root, l) = host();
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[sandbox]\n");
    std::fs::write(&toml, text).unwrap();
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(
        !needs.secrets.iter().any(|s| s.contains("SANDBOX")),
        "generated, not asked: {:?}",
        needs.secrets
    );
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let key = settings::envfile::value_of(&written, industry_host::creds::SANDBOX_TOKENS_KEY)
        .unwrap_or_else(|| panic!("no sandbox tokens key in {written}"));
    assert_eq!(key.len(), 64, "{key}");
    assert!(key.bytes().all(|b| b.is_ascii_hexdigit()), "{key}");
    assert!(
        said.iter()
            .any(|m| m == "generated INDUSTRY_SANDBOX_TOKENS_KEY"),
        "{said:?}"
    );

    // A second init on a host that holds the key leaves it as it is.
    let h = Host::default();
    absent_bridge(&h);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!(
            "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\n\
             INDUSTRY_SANDBOX_TOKENS_KEY={key}\n"
        ),
    );
    let mut said = Vec::new();
    run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(
        !said.iter().any(|m| m.contains("SANDBOX_TOKENS_KEY")),
        "{said:?}"
    );
    if let Some(written) = h.input_text("systemd-creds encrypt --name=industry.env") {
        assert_eq!(
            settings::envfile::value_of(&written, industry_host::creds::SANDBOX_TOKENS_KEY)
                .as_deref(),
            Some(key.as_str())
        );
    }
}

/// Without `[sandbox]` no sandbox runs, and no key is made for it.
#[test]
fn init_without_sandbox_generates_no_sandbox_tokens_key() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap_or_default();
    assert!(
        settings::envfile::value_of(&written, industry_host::creds::SANDBOX_TOKENS_KEY).is_none(),
        "{written}"
    );
    assert!(
        !said.iter().any(|m| m.contains("SANDBOX_TOKENS_KEY")),
        "{said:?}"
    );
}

/// A 1.0.x `[concierge]`, which 2.0 ignores.
fn with_concierge(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[concierge]\nlisten = \"0.0.0.0:8491\"\nurl = \"https://concierge.example.org\"\n\
         address_header = \"cf-connecting-ip\"\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n\n\
         [concierge.factory.acme-site]\nrepo = \"acme/site\"\n\
         dashboard = \"https://acme.example.org\"\nmcp_url = \"https://acme.example.org/mcp\"\n",
    );
    std::fs::write(&toml, text).unwrap();
}

#[test]
fn init_makes_no_key_for_a_1_0_concierge() {
    let (_root, l) = host();
    with_concierge(&l);
    let h = Host::default();
    absent_bridge(&h);
    let mut said = Vec::new();
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(
        !needs.secrets.iter().any(|s| s.contains("CONCIERGE")),
        "{:?}",
        needs.secrets
    );
    assert!(!said.iter().any(|m| m.contains("CONCIERGE")), "{said:?}");
    if let Some(written) = h.input_text("systemd-creds encrypt --name=industry.env") {
        assert!(!written.contains("CONCIERGE"), "{written}");
    }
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
    let asked = h.asked_as();
    assert!(
        asked
            .iter()
            .any(|(u, c)| u == "industry" && c.join(" ").starts_with("ssh-keygen -q -t ed25519")),
        "the deploy key was not asked for as industry: {asked:?}"
    );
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
    let (user, words) = h
        .asked_as()
        .into_iter()
        .find(|(_, c)| c.join(" ").contains(" clone "))
        .expect("the settings were asked to be cloned");
    assert_eq!(user, "industry", "the clone runs as the factory's user");
    let clone = words.join(" ");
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

/// Industry may not look into the folder of the person who starts `init`, and git ends
/// with 128 where it cannot see its own folder, so no git of industry's stays there.
#[test]
fn git_does_not_stand_in_the_folder_that_init_was_started_in() {
    let (_root, l) = host();
    std::fs::remove_dir_all(l.settings()).unwrap();
    let h = Host::default();
    h.answer("test -d", 1, "");
    // The fake clone makes no files, so the settings do not load.
    run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap_err();
    let asked = h.asked_as();
    for command in ["ls-remote", "clone"] {
        let (_, words) = asked
            .iter()
            .find(|(_, c)| c.iter().any(|w| w == command))
            .unwrap_or_else(|| panic!("no {command}: {asked:?}"));
        let at = words.iter().position(|w| w == command).unwrap();
        assert!(
            words[..at].windows(2).any(|w| w == ["-C", "/"]),
            "{words:?}"
        );
    }
}

/// Git does not stand in the caller's folder, so a path that begins there is refused by
/// its own words, before git is asked. Each form that git takes for an
/// address, and a path from the root, is asked as before; and a host that has its
/// checkout is not asked for the address again.
#[test]
fn a_settings_path_that_does_not_begin_at_the_root_is_refused() {
    let init = |url: &str, there: bool| {
        let (_root, l) = host();
        let h = Host::default();
        if !there {
            std::fs::remove_dir_all(l.settings()).unwrap();
            h.answer("test -d", 1, "");
        }
        let a = Answers {
            settings_url: url.to_owned(),
            ..answers()
        };
        let mut told = Vec::new();
        let say = &mut |line: &str| told.push(line.to_owned());
        let said = run(&h, &l, &a, &facts(), &mut Never, say).err();
        let refused = said.is_some_and(|e| {
            let is = e.contains("is a path without its") && e.contains("/etc/industry/init.toml");
            told.push(e);
            is
        });
        // The value can hold a secret: no word of the refusal is of it.
        assert!(
            !refused || !told.iter().any(|t| t.contains(url)),
            "{told:?}"
        );
        (refused, h.asked_as().len())
    };
    for url in [
        "./settings",
        "settings.d",
        "../settings.git",
        "~/settings",
        "a/b:c",
        "ghp_madeUpForThisTest0000@example.org/acme/settings",
    ] {
        assert_eq!(init(url, false), (true, 0), "{url}");
        assert!(!init(url, true).0, "{url}, with the checkout there");
    }
    for url in [
        "/srv/settings.git",
        "file:///srv/settings.git",
        "https://git.example.org/acme/settings",
        "ssh://git@example.org/acme/settings",
        "git@github.com:acme/settings.git",
        "host:settings.git",
    ] {
        let (refused, asked) = init(url, false);
        assert!(!refused && asked > 0, "{url}");
    }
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
    let calls = h.port().calls();
    assert!(calls.contains(&made(Some(tehas()))), "{calls:?}");
}

#[test]
fn names_added_later_are_set_on_the_bridge() {
    let (_root, l) = host();
    let a = Answers {
        names: Some("tehas".to_owned()),
        ..answers()
    };
    let set = Call::SetBridgeNames(tehas(), at());
    // No rules yet, then rules that are not the ones industry writes for
    // this address, such as those of before the zone was local.
    for other_rules in [false, true] {
        let h = Host::default();
        if other_rules {
            h.port()
                .with_bridge_names(&tehas(), "192.0.2.9".parse().unwrap());
        }
        run(&h, &l, &a, &facts(), &mut Never, &mut |_| {}).unwrap();
        let calls = h.port().calls();
        assert_eq!(calls.iter().filter(|c| **c == set).count(), 1, "{calls:?}");
    }
    let h = Host::default();
    h.port().with_bridge_names(&tehas(), at());
    run(&h, &l, &a, &facts(), &mut Never, &mut |_| {}).unwrap();
    assert!(
        h.port().never(|c| matches!(c, Call::SetBridgeNames(..))),
        "already right"
    );
}

/// init writes generated keys and asked tokens into a layer that is there
/// only after keeping the previous one, as `industry secrets set` does
/// (#1462).
#[test]
fn the_secrets_init_writes_keep_the_previous_layer_first() {
    let (_root, l) = host();
    let h = Host::default();
    absent_bridge(&h);
    let mut p = Script::default();
    p.hidden
        .extend(["ghp_x".into(), "main-token".into(), "backup-token".into()]);
    run(&h, &l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    let calls = h.calls.borrow();
    let at = l.credstore().join("industry.env").display().to_string();
    let cp = calls
        .iter()
        .position(|c| *c == format!("cp -p -- {at} {at}.previous"))
        .unwrap_or_else(|| panic!("{calls:?}"));
    let encrypt = calls
        .iter()
        .position(|c| c.starts_with("systemd-creds encrypt --name=industry.env"))
        .unwrap();
    assert!(cp < encrypt, "{calls:?}");
}

/// The example's workshop, which asks for the sign-in client.
pub fn with_workshop(l: &Layout) {
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    std::fs::write(dir.join("factories/acme-web/millwright.env"), "").unwrap();
}

/// What init waits for and what the doctor and the gateway name are one
/// list, in one order (#3112).
#[test]
fn init_waits_for_the_secrets_the_doctor_names() {
    let (_root, l) = host();
    with_workshop(&l);
    let h = Host::default();
    absent_bridge(&h);
    let needs = run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    assert_eq!(needs.secrets.len(), 5, "{:?}", needs.secrets);
    assert_eq!(needs.secrets, settings::secrets::unset(&s, |_| false));
}

/// Every secret the example with a workshop holds, but `without`.
fn secrets_but(without: &[&str]) -> String {
    [
        "INDUSTRY_GITHUB_APP_KEY=a",
        "INDUSTRY_GITHUB_CLIENT_ID=id-1",
        "INDUSTRY_GITHUB_CLIENT_SECRET=secret-1",
        "INDUSTRY_MODEL_TOKEN_MAIN=b",
        "INDUSTRY_MODEL_TOKEN_BACKUP=c",
        "INDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123",
        "INDUSTRY_GATEWAY_KEY_MILLWRIGHT=0123456789abcdef0123456789abcdef4567",
        "INDUSTRY_MCP_KEY_ACME_WEB=0123456789abcdef0123456789abcdef89ab",
    ]
    .iter()
    .filter(|l| !without.iter().any(|w| l.starts_with(&format!("{w}="))))
    .map(|l| format!("{l}\n"))
    .collect()
}

/// Whether the settings phase, over the layer `secrets` with `given` typed
/// in for what it lacks, left the gateway marked stale.
fn gateway_stale_after(l: &Layout, secrets: &str, given: &[&str]) -> bool {
    let h = Host::default();
    absent_bridge(&h);
    h.answer("systemd-creds decrypt", 0, secrets);
    let mut p = Script::default();
    p.hidden.extend(given.iter().map(|g| (*g).to_owned()));
    run(&h, l, &answers(), &facts(), &mut p, &mut |_| {}).unwrap();
    assert!(h.ran("systemd-creds encrypt"), "the secrets were written");
    l.gateway_stale().exists()
}

#[test]
fn the_apps_key_changed_marks_the_gateway_stale_whatever_the_settings_say_of_its_listener() {
    let without = secrets_but(&["INDUSTRY_GITHUB_APP_KEY"]);
    for named in [true, false] {
        let (_root, l) = host();
        if !named {
            common::without_adapter_listener(&l.settings());
        }
        assert!(
            gateway_stale_after(&l, &without, &["a"]),
            "every gateway reads the App's key; the listener is named: {named}"
        );
    }
}

#[test]
fn the_sign_in_client_changed_marks_the_gateway_stale_whatever_the_settings_say_of_its_listener() {
    for (name, given) in [
        ("INDUSTRY_GITHUB_CLIENT_ID", "id-2"),
        ("INDUSTRY_GITHUB_CLIENT_SECRET", "secret-2"),
    ] {
        for named in [true, false] {
            let (_root, l) = host();
            with_workshop(&l);
            if !named {
                common::without_adapter_listener(&l.settings());
            }
            assert!(
                gateway_stale_after(&l, &secrets_but(&[name]), &[given]),
                "every gateway reads {name}; the listener is named: {named}"
            );
        }
    }
}
