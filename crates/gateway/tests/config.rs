//! The settings fail closed: anything missing or malformed is refused.

use gateway::config::Config;

const KEY_A: &str = "ka-0123456789abcdef0123456789abcdef";
const KEY_B: &str = "kb-0123456789abcdef0123456789abcdef";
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
name = "fixer"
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
    refused(("name = \"fixer\"", "name = \"acme-web\""), "twice");
    refused(("pool = \"other\"", "pool = \"nowhere\""), "no pool");
    refused(("name = \"main\"", "name = \"Main\""), "not a name");
    refused(("name = \"fixer\"", "name = \"../x\""), "not a name");
}

#[test]
fn server_urls() {
    for bad in [
        "ftp://llm.example/v1",
        "https://llm.example/v1?x=1",
        "https://user:pw@llm.example/v1",
        "llm.example/v1",
        "https:///v1",
    ] {
        refused(("https://llm.example/v1/", bad), "not an http(s) URL");
    }
    refused(
        (
            "servers = [{ url = \"http://other.example/v1\" }]",
            "servers = []",
        ),
        "no server",
    );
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
