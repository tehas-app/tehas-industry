//! The settings fail closed: anything missing or malformed is refused.

use gateway::config::Config;

const KEY_A: &str = "ka-0123456789abcdef0123456789abcdef";
const KEY_B: &str = "kb-0123456789abcdef0123456789abcdef";
const KEY_CONCIERGE: &str = "kc-0123456789abcdef0123456789abcdef";
const TOKEN: &str = "upstream-token-xyz";

fn env(var: &str) -> Option<String> {
    match var {
        "KEY_A" => Some(KEY_A.into()),
        "KEY_B" => Some(KEY_B.into()),
        "KEY_SAME" => Some(KEY_A.into()),
        "KEY_SHORT" => Some("short".into()),
        "KEY_SPACE" => Some("has a space in it 0123456789abcdef".into()),
        "TOKEN" => Some(TOKEN.into()),
        "EMPTY" => Some(String::new()),
        _ => None,
    }
}

const GOOD: &str = r#"
listen = "127.0.0.1:8480"
records = "/tmp/records.jsonl"

[[pool]]
name = "main"
servers = [
  { url = "https://llm.example/v1/", token_env = "TOKEN" },
  { url = "http://fleet.example:8080/v1" },
]

[[pool]]
name = "other"
servers = [{ url = "http://other.example/v1" }]

[[caller]]
name = "acme-web"
pool = "main"
key_env = "KEY_A"

[[caller]]
name = "millwright"
pool = "other"
key_env = "KEY_B"
"#;

fn parse(text: &str) -> Result<Config, String> {
    Config::parse(text, env)
}

#[test]
fn a_good_file() {
    let c = parse(GOOD).unwrap();
    assert_eq!(c.listen.to_string(), "127.0.0.1:8480");
    let main = &c.pools["main"];
    assert_eq!(main.servers[0].url, "https://llm.example/v1");
    assert_eq!(main.servers[0].token.as_ref().unwrap().expose(), TOKEN);
    assert!(main.servers[1].token.is_none());
    assert_eq!(c.caller(KEY_A).unwrap().name, "acme-web");
    assert_eq!(c.caller(KEY_B).unwrap().pool, "other");
    assert!(c.caller("ka-0123456789abcdef0123456789abcdeX").is_none());
    assert!(c.caller("").is_none());
}

#[test]
fn no_secret_in_debug_output() {
    let shown = format!("{:?}", parse(GOOD).unwrap());
    assert!(!shown.contains(TOKEN));
    assert!(!shown.contains(KEY_A));
}

fn refused(change: (&str, &str), says: &str) {
    let text = GOOD.replacen(change.0, change.1, 1);
    assert_ne!(text, GOOD, "the change {change:?} applies");
    match parse(&text) {
        Ok(_) => panic!("{change:?} was accepted"),
        Err(e) => assert!(e.contains(says), "{change:?}: {e}"),
    }
}

#[test]
fn a_secret_not_set_or_unusable() {
    refused(("\"KEY_A\"", "\"KEY_NONE\""), "KEY_NONE is not set");
    refused(("\"TOKEN\"", "\"EMPTY\""), "EMPTY is empty");
    refused(("\"KEY_A\"", "\"KEY_SPACE\""), "has spaces");
    refused(("\"KEY_A\"", "\"KEY_SHORT\""), "shorter than 32");
    refused(("\"KEY_A\"", "\"key_a\""), "not a variable name");
}

#[test]
fn two_callers_with_one_key() {
    refused(("\"KEY_B\"", "\"KEY_SAME\""), "another caller's");
}

#[test]
fn names_pools_and_callers() {
    refused(("name = \"other\"", "name = \"main\""), "twice");
    refused(("name = \"millwright\"", "name = \"acme-web\""), "twice");
    refused(("pool = \"other\"", "pool = \"nowhere\""), "no pool");
    refused(("name = \"main\"", "name = \"Main\""), "not a name");
    refused(("name = \"millwright\"", "name = \"../x\""), "not a name");
    refused(("name = \"main\"", "name = \"main-\""), "not a name");
    refused(("name = \"acme-web\"", "name = \"acme-\""), "not a name");
    refused(
        (
            "name = \"acme-web\"",
            "name = \"acme-web\"\nproject = \"web-\"",
        ),
        "is not a name",
    );
}

#[test]
fn server_urls() {
    for bad in [
        "ftp://llm.example/v1",
        "https://llm.example/v1?x=1",
        "https://user:pw@llm.example/v1",
        "llm.example/v1",
        "https:///v1",
        "https://llm.example/v 1",
        "https://llm.example/v1#x",
    ] {
        refused(("https://llm.example/v1/", bad), "not an http(s) URL");
    }
}

#[test]
fn a_pool_may_have_no_server_yet() {
    let c = parse(&GOOD.replace(
        "servers = [{ url = \"http://other.example/v1\" }]",
        "servers = []",
    ))
    .unwrap();
    assert!(c.pools["other"].servers.is_empty());
    assert!(c.caller(KEY_B).is_some(), "its caller is still known");
}

#[test]
fn the_rest_of_the_file() {
    refused(("127.0.0.1:8480", "localhost"), "not an address");
    refused(("records = ", "recordz = "), "");
    refused(
        ("key_env = \"KEY_B\"", "key_env = \"KEY_B\"\nextra = 1"),
        "unknown field",
    );
    assert!(parse("listen = \"127.0.0.1:1\"\nrecords = \"/tmp/r\"\npool = []").is_err());
    assert!(parse("").is_err());
}

// --- From industry's settings -----------------------------------------------

/// The example tree, loaded. It has no `[engineer]`, `[fleet]` or `[obeya]`,
/// fields only the loader sets, and stops here if it gains one; a test sets
/// the public fields it needs.
fn loaded() -> settings::Settings {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let s = settings::load(&root).unwrap();
    assert!(!s.engineer_on() && !s.obeya_on());
    assert!(settings::view::fleet::Fleet::of(&s).is_err());
    s
}

/// Two factories in pool main: one uses industry's models, the other has
/// its own `models.json` and so is no caller.
fn industry(dir: &std::path::Path) -> settings::Settings {
    use std::collections::BTreeMap;
    let factory = |name: &str| {
        let d = dir.join(name);
        std::fs::create_dir_all(&d).unwrap();
        settings::Factory {
            models: Default::default(),
            name: name.to_owned(),
            dir: d,
            tag: "v0.8.0".to_owned(),
            pool: "main".to_owned(),
            size: "small".to_owned(),
            priority: decision::Priority::Normal,
            wip: None,
            machine: settings::FactoryMachine::default(),
            budget: settings::Budget::default(),
            tickets: None,
            wizard: None,
            obeya: None,
            milestones: None,
            release: None,
            alerts: settings::Alerts::default(),
            repo: "acme/web".to_owned(),
            domain: None,
            remanufacture: settings::Remanufacture::default(),
            patrol_product: false,
            om_outbox: None,
            app: None,
        }
    };
    let web = factory("acme-web");
    let own = factory("acme-own");
    std::fs::write(own.dir.join("models.json"), "{}").unwrap();
    let mut s = loaded();
    s.models = Default::default();
    s.backend = settings::Backend::Incus {
        user: "tehas".to_owned(),
        image: settings::IMAGE_DEFAULT.to_owned(),
        source: settings::Source::Checkout {
            platform: "/srv/tehas".to_owned(),
        },
    };
    s.pools = BTreeMap::from([(
        "main".to_owned(),
        settings::Pool {
            ceiling: 1,
            max_wait: 86_400,
            stuck_after: settings::STUCK_AFTER_DEFAULT,
            budget: settings::Budget::default(),
        },
    )]);
    s.sizes = BTreeMap::new();
    s.factories = BTreeMap::from([("acme-web".to_owned(), web), ("acme-own".to_owned(), own)]);
    s.gateway = Some(settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: Some("/tmp/records.jsonl".into()),
        servers: BTreeMap::from([(
            "main".to_owned(),
            vec![settings::Server {
                models: Default::default(),
                url: "https://llm.example/v1".to_owned(),
                token_env: Some("INDUSTRY_MODEL_TOKEN_MAIN".to_owned()),
            }],
        )]),
        models: "{}".to_owned(),
        catalog: None,
    });
    s.millwright = None;
    s.workshop = None;
    s.notes = Vec::new();
    s.refused = BTreeMap::new();
    s.github = Some(settings::Github { app_id: 1 });
    s.concierge = None;
    s.wizard = None;
    s.archive = None;
    s.warehouse = None;
    s.disk = Default::default();
    s.developers = Default::default();
    s.skills = Default::default();
    s.patrol = None;
    s
}

#[test]
fn from_settings_keeps_a_pool_with_no_server() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.gateway
        .as_mut()
        .unwrap()
        .servers
        .insert("main".to_owned(), Vec::new());
    let c = Config::from_settings(&s, industry_env).unwrap();
    assert!(c.pools["main"].servers.is_empty());
    assert_eq!(c.caller(KEY_A).unwrap().pool, "main");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn industry_env(var: &str) -> Option<String> {
    match var {
        "INDUSTRY_MODEL_TOKEN_MAIN" => Some(TOKEN.into()),
        "INDUSTRY_GATEWAY_KEY_ACME_WEB" => Some(KEY_A.into()),
        _ => None,
    }
}

fn scratch() -> testing::TestDir {
    testing::TestDir::new("gateway-settings")
}

#[test]
fn industry_settings_give_the_pools_and_the_factories_as_callers() {
    let dir = scratch();
    let c = Config::from_settings(&industry(&dir), industry_env).unwrap();
    assert_eq!(c.listen.to_string(), "192.0.2.1:8480");
    assert_eq!(
        c.pools["main"].servers[0].token.as_ref().unwrap().expose(),
        TOKEN
    );
    let caller = c.caller(KEY_A).unwrap();
    assert_eq!(
        (caller.name.as_str(), caller.pool.as_str()),
        ("acme-web", "main")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_factory_using_industrys_models_needs_its_key() {
    let dir = scratch();
    let e = Config::from_settings(&industry(&dir), |v| match v {
        "INDUSTRY_GATEWAY_KEY_ACME_WEB" => None,
        v => industry_env(v),
    })
    .unwrap_err();
    assert!(
        e.contains("INDUSTRY_GATEWAY_KEY_ACME_WEB is not set"),
        "{e}"
    );
    assert!(
        !e.contains("ACME_OWN"),
        "a factory with its own models is no caller"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A server's token goes over plain http only to a local address (#1179). A
/// server with no token is sent no key, and is taken in plain http anywhere.
#[test]
fn a_token_over_plain_http_off_the_network_is_refused() {
    let env = |v: &str| (v == "TOKEN").then(|| "t0ken".to_owned());
    let pool = |servers: &str| {
        format!(
            "listen = \"127.0.0.1:8480\"\nrecords = \"/tmp/r.jsonl\"\n[[pool]]\nname = \"main\"\nservers = [{servers}]\n"
        )
    };
    // A name is judged where the gateway connects, by its address: net's
    // `connect` tests hold the connector to that.
    for bad in [
        "{ url = \"http://8.8.8.8/v1\", token_env = \"TOKEN\" }",
        "{ url = \"http://1.1.1.1/v1\", token_env = \"TOKEN\" }",
    ] {
        let e = Config::parse(&pool(bad), env).err().unwrap();
        assert!(
            e.contains("pool main: server") && e.contains("use https"),
            "{bad}: {e}"
        );
        assert!(!e.contains("t0ken"), "the token is never shown");
    }
    for good in [
        "{ url = \"https://llm.example/v1\", token_env = \"TOKEN\" }",
        "{ url = \"http://192.0.2.7:8080/v1\", token_env = \"TOKEN\" }",
        "{ url = \"http://127.0.0.1:8080/v1\", token_env = \"TOKEN\" }",
        "{ url = \"http://fleet.example/v1\" }",
    ] {
        Config::parse(&pool(good), env).unwrap_or_else(|e| panic!("{good}: {e}"));
    }
}

#[test]
fn no_gateway_section_is_refused() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.gateway = None;
    assert!(
        Config::from_settings(&s, industry_env)
            .unwrap_err()
            .contains("no [gateway]")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn millwright_is_a_caller_with_a_key_of_its_own() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.millwright = Some(settings::Millwright {
        model: "m".into(),
        pool: "main".into(),
        tickets: "/srv/tickets.db".into(),
        factories: std::collections::BTreeMap::new(),
    });
    let key = "k".repeat(40);
    let env = |var: &str| match var {
        "INDUSTRY_GATEWAY_KEY_MILLWRIGHT" => Some(key.clone()),
        v => industry_env(v),
    };
    let c = Config::from_settings(&s, env).unwrap();
    assert_eq!(c.caller(&key).unwrap().name, "millwright");
    s.millwright = None;
    let c = Config::from_settings(&s, env).unwrap();
    assert!(c.caller(&key).is_none());
}

#[test]
fn chat_alone_is_a_gateway_caller() {
    // The chat calls the gateway with millwright's key, so a chat without
    // [millwright] still needs that key to be a caller, on the chat's pool.
    let dir = scratch();
    let mut s = industry(&dir);
    s.workshop = Some(settings::Workshop {
        listen: "127.0.0.1:8490".parse().unwrap(),
        factories: vec!["acme-web".into()],
        pass_minutes: 15,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        model: "m".into(),
        pool: "main".into(),
        vision_model: None,
        url: None,
        tickets: settings::Tickets::Labels,
        wizard: false,
        obeya: false,
        terminal_chat: false,
        senders: Default::default(),
    });
    let key = "k".repeat(40);
    let env = |var: &str| match var {
        "INDUSTRY_GATEWAY_KEY_MILLWRIGHT" => Some(key.clone()),
        v => industry_env(v),
    };
    let c = Config::from_settings(&s, env).unwrap();
    let caller = c.caller(&key).unwrap();
    assert_eq!(
        (caller.name.as_str(), caller.pool.as_str()),
        ("millwright", "main")
    );
    let e = Config::from_settings(&s, industry_env).unwrap_err();
    assert!(
        e.contains("INDUSTRY_GATEWAY_KEY_MILLWRIGHT is not set"),
        "{e}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

fn concierge(pool: &str) -> settings::Concierge {
    settings::Concierge {
        listen: "0.0.0.0:8491".parse().unwrap(),
        url: "https://concierge.example.org".into(),
        address_header: "cf-connecting-ip".into(),
        label: settings::CONCIERGE_LABEL_DEFAULT.into(),
        model: "m".into(),
        pool: pool.into(),
        limits: settings::Limits::default(),
        factories: std::collections::BTreeMap::new(),
    }
}

#[test]
fn concierge_is_a_caller_of_its_pool() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.gateway.as_mut().unwrap().servers.insert(
        "other".to_owned(),
        vec![settings::Server {
            models: Default::default(),
            url: "http://other.example/v1".to_owned(),
            token_env: None,
        }],
    );
    s.concierge = Some(concierge("other"));
    let key = "k".repeat(40);
    let env = |var: &str| match var {
        "INDUSTRY_GATEWAY_KEY_CONCIERGE" => Some(key.clone()),
        v => industry_env(v),
    };
    let c = Config::from_settings(&s, env).unwrap();
    let caller = c.caller(&key).unwrap();
    assert_eq!(
        (caller.name.as_str(), caller.pool.as_str()),
        (settings::CONCIERGE, "other")
    );
    s.concierge = None;
    let c = Config::from_settings(&s, env).unwrap();
    assert!(c.caller(&key).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn concierge_without_its_key_is_left_out_and_the_rest_still_run() {
    // [concierge] reaches the settings by the five-minute pull, before init
    // makes the key. A restart then must not stop every factory's models.
    let dir = scratch();
    let mut s = industry(&dir);
    s.concierge = Some(concierge("main"));
    let c = Config::from_settings(&s, industry_env).unwrap();
    assert_eq!(
        c.left_out,
        ["caller concierge: INDUSTRY_GATEWAY_KEY_CONCIERGE is not set"]
    );
    assert_eq!(c.caller(KEY_A).unwrap().name, "acme-web");
    assert!(c.caller("").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn concierge_with_a_bad_key_stops_the_gateway() {
    // Only a key that is not there is waited for: a wrong one is a mistake.
    let dir = scratch();
    let mut s = industry(&dir);
    s.concierge = Some(concierge("main"));
    for (key, says) in [
        ("", "empty or has spaces"),
        ("has spaces", "empty or has spaces"),
        ("short", "shorter than"),
    ] {
        let e = Config::from_settings(&s, |var| match var {
            "INDUSTRY_GATEWAY_KEY_CONCIERGE" => Some(key.into()),
            v => industry_env(v),
        })
        .unwrap_err();
        assert!(e.contains(says), "{e}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_caller_in_use_without_its_key_stops_the_gateway() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.concierge = Some(concierge("main"));
    let e = Config::from_settings(&s, |var| match var {
        "INDUSTRY_GATEWAY_KEY_ACME_WEB" => None,
        v => industry_env(v),
    })
    .unwrap_err();
    assert!(
        e.contains("INDUSTRY_GATEWAY_KEY_ACME_WEB is not set"),
        "{e}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_is_left_out_with_the_key_there() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.concierge = Some(concierge("main"));
    let c = Config::from_settings(&s, |var| match var {
        "INDUSTRY_GATEWAY_KEY_CONCIERGE" => Some(KEY_CONCIERGE.into()),
        v => industry_env(v),
    })
    .unwrap();
    assert!(c.left_out.is_empty(), "{:?}", c.left_out);
    assert_eq!(c.caller(KEY_CONCIERGE).unwrap().name, "concierge");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn concierge_shares_a_key_with_no_one() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.concierge = Some(concierge("main"));
    let e = Config::from_settings(&s, |var| match var {
        "INDUSTRY_GATEWAY_KEY_CONCIERGE" => Some(KEY_A.into()),
        v => industry_env(v),
    })
    .unwrap_err();
    assert!(e.contains("another caller's"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn no_records_anywhere_is_refused() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.gateway.as_mut().unwrap().records = None;
    let e = Config::from_settings(&s, industry_env).unwrap_err();
    assert!(e.contains("--records"), "{e}");
}

#[test]
fn the_secrets_file_is_the_only_source() {
    let dir = scratch();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("industry.env"),
        "INDUSTRY_MODEL_TOKEN_MAIN=from-the-file\nexport INDUSTRY_GATEWAY_KEY_ACME_WEB='ka-0123456789abcdef0123456789abcdef'\n",
    )
    .unwrap();
    let vars = gateway::config::secrets_file(&dir).unwrap();
    let c = Config::from_settings(&industry(&dir), |v| vars.get(v).cloned()).unwrap();
    assert_eq!(
        c.pools["main"].servers[0].token.as_ref().unwrap().expose(),
        "from-the-file"
    );
    assert!(c.caller(KEY_A).is_some());
    assert!(
        gateway::config::secrets_file(&dir.join("none")).is_err(),
        "a missing file is refused, not an empty set"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

fn developer(name: &str, project: &str) -> settings::Developer {
    settings::Developer {
        name: name.to_owned(),
        project: project.to_owned(),
        pool: "main".to_owned(),
    }
}

const KEY_PERSON: &str = "person-key-0123456789abcdef0123456789";

#[test]
fn a_person_is_a_caller_whose_calls_count_toward_their_project() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.developers
        .insert("alice".to_owned(), developer("alice", "acme-web"));
    let c = Config::from_settings(&s, |var| match var {
        "INDUSTRY_GATEWAY_KEY_DEV_ALICE" => Some(KEY_PERSON.into()),
        v => industry_env(v),
    })
    .unwrap();
    let caller = c.caller(KEY_PERSON).unwrap();
    assert_eq!(
        (
            caller.name.as_str(),
            caller.project.as_deref(),
            caller.pool.as_str()
        ),
        ("alice", Some("acme-web"), "main")
    );
    assert_eq!(c.caller(KEY_A).unwrap().project, None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_person_without_a_key_is_left_out_and_the_factories_still_run() {
    // `industry developer key` makes the key after the settings name the
    // person, so a restart in between must not stop the factories' models.
    let dir = scratch();
    let mut s = industry(&dir);
    s.developers
        .insert("alice".to_owned(), developer("alice", "acme-web"));
    let c = Config::from_settings(&s, industry_env).unwrap();
    assert_eq!(
        c.left_out,
        ["caller alice: INDUSTRY_GATEWAY_KEY_DEV_ALICE is not set"]
    );
    assert_eq!(c.caller(KEY_A).unwrap().name, "acme-web");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_persons_short_key_stops_the_gateway() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.developers
        .insert("alice".to_owned(), developer("alice", "acme-web"));
    let e = Config::from_settings(&s, |var| match var {
        "INDUSTRY_GATEWAY_KEY_DEV_ALICE" => Some("short".into()),
        v => industry_env(v),
    })
    .unwrap_err();
    assert!(e.contains("shorter than"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_server_may_name_its_models() {
    let text = GOOD.replacen(
        r#"token_env = "TOKEN" }"#,
        r#"token_env = "TOKEN", models = ["coder"] }"#,
        1,
    );
    let c = parse(&text).unwrap();
    let main = &c.pools["main"];
    assert_eq!(main.servers[0].models, Some(vec!["coder".to_owned()]));
    assert!(main.servers[1].models.is_none());
    assert!(main.servers[0].serves(Some("coder")));
    assert!(!main.servers[0].serves(Some("chat")));
    assert!(
        main.servers[0].serves(None),
        "a call of no model goes anywhere"
    );
    assert!(main.servers[1].serves(Some("chat")));
    assert!(main.routes_by_model());
    assert!(!c.pools["other"].routes_by_model());
}

#[test]
fn a_server_with_no_models_is_refused() {
    refused(
        (
            r#"token_env = "TOKEN" }"#,
            r#"token_env = "TOKEN", models = [] }"#,
        ),
        "takes no call",
    );
}

#[test]
fn from_settings_carries_a_servers_models() {
    let dir = scratch();
    let mut s = industry(&dir);
    s.gateway.as_mut().unwrap().servers.get_mut("main").unwrap()[0].models =
        Some(vec!["coder".to_owned()]);
    let c = Config::from_settings(&s, industry_env).unwrap();
    assert_eq!(
        c.pools["main"].servers[0].models,
        Some(vec!["coder".to_owned()])
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
