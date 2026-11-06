//! The front proxy's rules, each a pure function: the routing table, the
//! cookies, the signed path tokens, the access decision and its cache, the
//! sessions, the health word and the secrets file.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use front::access::{
    self, Cache, FRESH, GitHub, Permission, Unreachable, Verdict, permission_from, private_from,
    verdict,
};
use front::github::Api;
use front::route::{EdgeName, Route, route};
use front::session::{CODE_LIFE, LOGIN_LIFE, STATE_LIFE, Sessions};
use front::{cookie, health, machine, secrets, token, util};
use hyper::StatusCode;
use ring::hmac;
use settings::Exposed;

fn factories() -> BTreeMap<String, Exposed> {
    let mut f = BTreeMap::new();
    for (name, public) in [("acme", false), ("tehas-tehas", true)] {
        f.insert(
            name.to_owned(),
            Exposed {
                repo: format!("janit/{name}"),
                public,
            },
        );
    }
    f
}

// --- The routing table -------------------------------------------------------

#[test]
fn names_route_to_the_dashboard_the_edge_or_the_login() {
    let f = factories();
    let r = |h: &str| route(h, "example.org", &f);
    let dash = |p: &str| Route::Dashboard {
        project: p.to_owned(),
    };
    let edge = |p: &str, name| Route::Edge {
        project: p.to_owned(),
        name,
    };

    assert_eq!(r("login.example.org"), Route::Login);
    assert_eq!(r("acme.example.org"), dash("acme"));
    assert_eq!(r("ACME.Example.org:443"), dash("acme"), "case and port");
    assert_eq!(r("acme.example.org."), dash("acme"), "a final dot");
    assert_eq!(r("tehas-tehas.example.org"), dash("tehas-tehas"));
    assert_eq!(
        r("uat-12.acme.example.org"),
        edge("acme", EdgeName::Preview(12))
    );
    assert_eq!(
        r("lab-7.acme.example.org"),
        edge("acme", EdgeName::Ticket(7))
    );
    assert_eq!(r("lab.acme.example.org"), edge("acme", EdgeName::Lab));
    assert_eq!(
        r("uat-999999999.acme.example.org"),
        edge("acme", EdgeName::Preview(999_999_999))
    );
}

#[test]
fn other_names_are_unknown() {
    let f = factories();
    for h in [
        "",
        "example.org",
        "nothing.example.org",
        "acme.example.com",
        "acme-example.org",
        "evilexample.org",
        "acme.evilexample.org",
        "www.acme.example.org",
        "uat-0.acme.example.org",
        "uat-01.acme.example.org",
        "uat-x.acme.example.org",
        "uat-.acme.example.org",
        "uat-1234567890.acme.example.org",
        "lab-1.uat-1.acme.example.org",
        "uat-1.nothing.example.org",
        "uat-1.login.example.org",
        "x.login.example.org",
    ] {
        assert_eq!(route(h, "example.org", &f), Route::Unknown, "{h:?}");
    }
}

// --- Cookies -------------------------------------------------------------------

#[test]
fn cookies_are_host_only_secure_http_only_and_lax() {
    let c = cookie::set(cookie::SESSION, "abc", 3600);
    assert!(cookie::SESSION.starts_with("__Host-"));
    assert!(cookie::LOGIN_SESSION.starts_with("__Host-"));
    assert!(c.starts_with("__Host-industry=abc;"), "{c}");
    for part in [
        "Path=/",
        "Secure",
        "HttpOnly",
        "SameSite=Lax",
        "Max-Age=3600",
    ] {
        assert!(c.split("; ").any(|p| p == part), "{part} not in {c}");
    }
    assert!(
        !c.to_ascii_lowercase().contains("domain="),
        "host-only: {c}"
    );
    assert!(cookie::clear(cookie::SESSION).ends_with("Max-Age=0"));
}

#[test]
fn cookie_values_are_read_by_exact_name() {
    let headers = ["a=1; __Host-industry=s1", "__Host-industry-login=l1"];
    assert_eq!(
        cookie::values(headers.into_iter(), cookie::SESSION),
        vec!["s1"]
    );
    assert_eq!(
        cookie::values(headers.into_iter(), cookie::LOGIN_SESSION),
        vec!["l1"]
    );
    assert!(cookie::values(["a=1"].into_iter(), cookie::SESSION).is_empty());
}

#[test]
fn the_proxys_cookies_are_stripped_and_others_kept() {
    assert_eq!(
        cookie::strip("app=1; __Host-industry=s; theme=dark").as_deref(),
        Some("app=1; theme=dark")
    );
    assert_eq!(
        cookie::strip("__Host-industry-login=x;__Host-industry=s").as_deref(),
        None
    );
    assert_eq!(cookie::strip("app=1").as_deref(), Some("app=1"));
    assert_eq!(cookie::strip("").as_deref(), None);

    assert!(cookie::sets_ours("__Host-industry=evil; Path=/; Secure"));
    assert!(cookie::sets_ours(" __Host-industry-login=x"));
    assert!(!cookie::sets_ours("app=1; Path=/"));
}

// --- Signed path tokens ------------------------------------------------------

fn key(b: u8) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, &[b; 32])
}

#[test]
fn a_token_is_good_for_its_ticket_until_it_expires() {
    let k = key(1);
    let t = token::sign(&k, "acme", 7, 1000 + token::LIFE);
    assert!(token::verify(&k, &t, "acme", 7, 1000));
    assert!(token::verify(&k, &t, "acme", 7, 1000 + token::LIFE - 1));
    assert!(
        !token::verify(&k, &t, "acme", 7, 1000 + token::LIFE),
        "expired"
    );
    assert!(!token::verify(&k, &t, "acme", 8, 1000), "another ticket");
    assert!(!token::verify(&k, &t, "other", 7, 1000), "another project");
    assert!(!token::verify(&key(2), &t, "acme", 7, 1000), "another key");
}

#[test]
fn a_tampered_token_is_refused() {
    let k = key(1);
    let t = token::sign(&k, "acme", 7, 5000);
    let (expires, tag) = t.split_once('-').unwrap();
    // A later expiry with the same tag.
    assert!(!token::verify(
        &k,
        &format!("9{expires}-{tag}"),
        "acme",
        7,
        1000
    ));
    // One character of the tag changed.
    let mut changed = tag.to_owned();
    let last = if changed.ends_with('0') { "1" } else { "0" };
    changed.replace_range(changed.len() - 1.., last);
    assert!(!token::verify(
        &k,
        &format!("{expires}-{changed}"),
        "acme",
        7,
        1000
    ));
    for bad in [
        "",
        "-",
        "5000",
        "5000-",
        "x-00",
        "5000-zz",
        &format!("{expires}-{}", &tag[2..]),
    ] {
        assert!(!token::verify(&k, bad, "acme", 7, 1000), "{bad:?}");
    }
}

#[test]
fn a_token_path_splits_into_the_token_and_the_rest() {
    assert_eq!(
        token::split("/t/abc/files/x.js"),
        Some(("abc", "/files/x.js"))
    );
    assert_eq!(token::split("/t/abc/"), Some(("abc", "/")));
    assert_eq!(token::split("/t/abc"), Some(("abc", "")));
    assert_eq!(token::split("/files/x.js"), None);
}

// --- The access decision -------------------------------------------------------

#[test]
fn read_or_more_lets_in_and_none_lets_in_only_on_a_public_repository() {
    use Permission::{None as Nothing, Read};
    assert_eq!(verdict(Ok(Read), None), Verdict::Allowed);
    assert_eq!(verdict(Ok(Nothing), Some(Ok(false))), Verdict::Allowed);
    assert_eq!(verdict(Ok(Nothing), Some(Ok(true))), Verdict::Denied);
    assert_eq!(
        verdict(Ok(Nothing), Some(Err(Unreachable))),
        Verdict::Unknown
    );
    assert_eq!(verdict(Ok(Nothing), None), Verdict::Unknown);
    assert_eq!(verdict(Err(Unreachable), None), Verdict::Unknown);
}

#[test]
fn githubs_answers_are_read_and_anything_odd_is_unreachable() {
    for p in ["admin", "maintain", "write", "triage", "read"] {
        let body = format!(r#"{{"permission":"{p}"}}"#);
        assert_eq!(permission_from(200, body.as_bytes()), Ok(Permission::Read));
    }
    assert_eq!(
        permission_from(200, br#"{"permission":"none"}"#),
        Ok(Permission::None)
    );
    assert_eq!(permission_from(404, b""), Ok(Permission::None));
    assert_eq!(
        permission_from(200, br#"{"permission":"owner"}"#),
        Err(Unreachable)
    );
    assert_eq!(permission_from(200, b"not json"), Err(Unreachable));
    for status in [401, 403, 429, 500, 502] {
        assert_eq!(permission_from(status, b"{}"), Err(Unreachable), "{status}");
    }

    assert_eq!(private_from(200, br#"{"private":false}"#), Ok(false));
    assert_eq!(private_from(200, br#"{"private":true}"#), Ok(true));
    assert_eq!(private_from(404, b""), Ok(true), "the bot cannot see it");
    assert_eq!(private_from(200, b"{}"), Err(Unreachable));
    assert_eq!(private_from(503, b""), Err(Unreachable));
}

#[test]
fn an_answer_is_kept_ten_minutes() {
    assert_eq!(FRESH, 600);
    let mut c = Cache::default();
    c.put("janit/acme", "Visitor", true, 1000);
    assert_eq!(
        c.get("janit/acme", "visitor", 1000),
        Some(true),
        "logins ignore case"
    );
    assert_eq!(c.get("janit/acme", "visitor", 1000 + FRESH - 1), Some(true));
    assert_eq!(c.get("janit/acme", "visitor", 1000 + FRESH), None);
    assert_eq!(c.get("janit/other", "visitor", 1000), None);
    assert_eq!(
        c.get("janit/acme", "visitor", 999),
        None,
        "a clock that went back"
    );
}

/// GitHub as a test sets it, counting what it is asked.
struct Fake {
    permission: Mutex<Result<Permission, Unreachable>>,
    private: Mutex<Result<bool, Unreachable>>,
    asked: AtomicU32,
}

impl Fake {
    fn new(
        permission: Result<Permission, Unreachable>,
        private: Result<bool, Unreachable>,
    ) -> Fake {
        Fake {
            permission: Mutex::new(permission),
            private: Mutex::new(private),
            asked: AtomicU32::new(0),
        }
    }
}

impl GitHub for Fake {
    async fn permission(&self, _: &str, _: &str) -> Result<Permission, Unreachable> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        *self.permission.lock().unwrap()
    }
    async fn private(&self, _: &str) -> Result<bool, Unreachable> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        *self.private.lock().unwrap()
    }
    async fn sign_in(&self, _: &str) -> Result<String, String> {
        Err("not here".into())
    }
}

#[tokio::test]
async fn the_check_asks_github_once_in_ten_minutes() {
    let gh = Fake::new(Ok(Permission::Read), Ok(true));
    let cache = Mutex::new(Cache::default());
    let check = |now| access::check(&gh, &cache, "janit/acme", "visitor", now);
    assert_eq!(check(1000).await, Verdict::Allowed);
    assert_eq!(check(1000 + FRESH - 1).await, Verdict::Allowed);
    assert_eq!(gh.asked.load(Ordering::SeqCst), 1, "kept");

    // Removed from the repository: seen once the answer is old.
    *gh.permission.lock().unwrap() = Ok(Permission::None);
    assert_eq!(check(1000 + FRESH).await, Verdict::Denied);
    assert_eq!(
        gh.asked.load(Ordering::SeqCst),
        3,
        "permission, then visibility"
    );
}

#[tokio::test]
async fn github_unreachable_is_a_refusal_and_is_not_kept() {
    let gh = Fake::new(Err(Unreachable), Ok(false));
    let cache = Mutex::new(Cache::default());
    assert_eq!(
        access::check(&gh, &cache, "janit/acme", "visitor", 1000).await,
        Verdict::Unknown
    );
    // GitHub is back: asked again at once.
    *gh.permission.lock().unwrap() = Ok(Permission::Read);
    assert_eq!(
        access::check(&gh, &cache, "janit/acme", "visitor", 1001).await,
        Verdict::Allowed
    );
}

#[tokio::test]
async fn an_old_answer_does_not_stand_in_for_an_unreachable_github() {
    let gh = Fake::new(Ok(Permission::Read), Ok(true));
    let cache = Mutex::new(Cache::default());
    assert_eq!(
        access::check(&gh, &cache, "janit/acme", "visitor", 1000).await,
        Verdict::Allowed
    );
    *gh.permission.lock().unwrap() = Err(Unreachable);
    assert_eq!(
        access::check(&gh, &cache, "janit/acme", "visitor", 1000 + FRESH).await,
        Verdict::Unknown
    );
}

#[tokio::test]
async fn a_public_repository_lets_any_signed_in_account_in() {
    let gh = Fake::new(Ok(Permission::None), Ok(false));
    let cache = Mutex::new(Cache::default());
    assert_eq!(
        access::check(&gh, &cache, "janit/tehas", "anyone", 1000).await,
        Verdict::Allowed
    );
}

/// Front takes settings' login rule: a login it refuses never reaches
/// GitHub, so the real client answers with no network at all.
#[tokio::test]
async fn front_refuses_a_login_the_settings_rule_refuses() {
    let api = Api::new(
        "id",
        secrets::Secret::new("secret"),
        secrets::Bot::Token(secrets::Secret::new("token")),
        "https://example.org/callback",
    );
    for login in ["a-", "-a", "a--b", "", &"a".repeat(40)] {
        assert!(!settings::is_login(login), "{login:?}");
        assert_eq!(
            api.permission("tehas/tehas", login).await,
            Ok(Permission::None),
            "{login:?}"
        );
    }
    for login in ["a", "A-b", &"a".repeat(39)] {
        assert!(settings::is_login(login), "{login:?}");
    }
}

// --- Sessions ----------------------------------------------------------------

#[test]
fn a_code_opens_one_session_at_its_own_name_once() {
    let mut s = Sessions::default();
    assert!(s.open_login("L", "visitor", "csrf", 1000));
    assert!(s.add_code("C", "acme.example.org", "L", 1000));
    assert_eq!(
        s.redeem("C", "uat-1.acme.example.org", "N0", 1001),
        None,
        "another name"
    );
    assert!(s.add_code("C", "acme.example.org", "L", 1000));
    assert_eq!(
        s.redeem("C", "acme.example.org", "N1", 1001),
        Some(LOGIN_LIFE - 1)
    );
    assert_eq!(s.redeem("C", "acme.example.org", "N2", 1001), None, "used");
    assert_eq!(s.name("N1", "acme.example.org", 1002), Some("visitor"));
    assert_eq!(
        s.name("N1", "uat-1.acme.example.org", 1002),
        None,
        "per name"
    );
    assert_eq!(s.name("N2", "acme.example.org", 1002), None);

    assert!(s.add_code("D", "acme.example.org", "L", 1000));
    assert_eq!(
        s.redeem("D", "acme.example.org", "N3", 1000 + CODE_LIFE),
        None,
        "too old"
    );
    assert!(
        !s.add_code("E", "acme.example.org", "nobody", 1000),
        "no such sign-in"
    );
}

#[test]
fn signing_out_ends_every_names_session() {
    let mut s = Sessions::default();
    s.open_login("L", "visitor", "csrf", 1000);
    for (code, host, id) in [
        ("C1", "acme.example.org", "N1"),
        ("C2", "lab.acme.example.org", "N2"),
    ] {
        s.add_code(code, host, "L", 1000);
        s.redeem(code, host, id, 1000).unwrap();
    }
    s.add_code("C3", "uat-1.acme.example.org", "L", 1000);
    s.close_login("L");
    assert_eq!(s.login("L", 1001), None);
    assert_eq!(s.name("N1", "acme.example.org", 1001), None);
    assert_eq!(s.name("N2", "lab.acme.example.org", 1001), None);
    assert_eq!(s.redeem("C3", "uat-1.acme.example.org", "N3", 1001), None);
}

#[test]
fn a_session_ends_with_its_sign_in() {
    let mut s = Sessions::default();
    s.open_login("L", "visitor", "csrf", 1000);
    s.add_code("C", "acme.example.org", "L", 1000);
    s.redeem("C", "acme.example.org", "N", 1000).unwrap();
    assert!(
        s.name("N", "acme.example.org", 1000 + LOGIN_LIFE - 1)
            .is_some()
    );
    assert!(s.name("N", "acme.example.org", 1000 + LOGIN_LIFE).is_none());
}

#[test]
fn a_github_state_is_good_once_and_for_a_while() {
    let mut s = Sessions::default();
    s.add_state("S", "https://acme.example.org/", 1000);
    assert_eq!(
        s.take_state("S", 1001).as_deref(),
        Some("https://acme.example.org/")
    );
    assert_eq!(s.take_state("S", 1001), None);
    s.add_state("T", "https://acme.example.org/", 1000);
    assert_eq!(s.take_state("T", 1000 + STATE_LIFE), None);
}

// --- Health ------------------------------------------------------------------

#[test]
fn health_is_one_word() {
    let w = |a: Option<(u16, &[u8])>| health::word(a);
    assert_eq!(
        w(Some((200, br#"{"status":"pass","checks":{}}"#))),
        (StatusCode::OK, "ok")
    );
    assert_eq!(
        w(Some((200, br#"{"status":"warn"}"#))),
        (StatusCode::OK, "warn")
    );
    let down = (StatusCode::SERVICE_UNAVAILABLE, "down");
    assert_eq!(w(Some((503, br#"{"status":"fail"}"#))), down);
    assert_eq!(w(Some((200, br#"{"status":"fail"}"#))), down);
    assert_eq!(w(Some((200, b"<html>"))), down);
    assert_eq!(w(Some((404, b""))), down);
    assert_eq!(w(None), down, "no answer");
}

// --- Machines ------------------------------------------------------------------

#[test]
fn the_machines_address_is_eth0s_global_ipv4() {
    let state = br#"{"status":"Running","network":{
        "docker0":{"addresses":[{"family":"inet","address":"198.51.100.1","scope":"global"}]},
        "eth0":{"addresses":[
            {"family":"inet6","address":"fe80::1","scope":"link"},
            {"family":"inet6","address":"2001:db8::5","scope":"global"},
            {"family":"inet","address":"192.0.2.3","scope":"global"}]},
        "lo":{"addresses":[{"family":"inet","address":"127.0.0.1","scope":"local"}]}}}"#;
    assert_eq!(
        machine::address_from_state(state),
        Some("192.0.2.3".parse().unwrap())
    );
    let v6 = br#"{"network":{"eth0":{"addresses":[{"family":"inet6","address":"2001:db8::5","scope":"global"}]}}}"#;
    assert_eq!(
        machine::address_from_state(v6),
        Some("2001:db8::5".parse().unwrap())
    );
    for none in [
        &br#"{"network":null}"#[..],
        br#"{"network":{"docker0":{"addresses":[{"family":"inet","address":"198.51.100.1","scope":"global"}]}}}"#,
        br#"{"network":{"eth0":{"addresses":[{"family":"inet6","address":"fe80::1","scope":"link"}]}}}"#,
        b"not json",
    ] {
        assert_eq!(machine::address_from_state(none), None);
    }
}

#[test]
fn an_address_is_kept_a_minute() {
    let mut k = machine::Kept::default();
    let a = "192.0.2.3".parse().unwrap();
    k.put("acme", a, 1000);
    assert_eq!(k.get("acme", 1000 + machine::KEEP - 1), Some(a));
    assert_eq!(k.get("acme", 1000 + machine::KEEP), None);
    k.forget("acme");
    assert_eq!(k.get("acme", 1000), None);
}

// --- Secrets -------------------------------------------------------------------

#[test]
fn the_secrets_file_needs_both_values_and_never_repeats_one() {
    let s = secrets::parse(
        "# the proxy's\nexport INDUSTRY_OAUTH_CLIENT_SECRET=\"c-secret-value\"\nGH_TOKEN=ghp_bot\nOTHER=x\n",
    )
    .unwrap();
    assert_eq!(s.client_secret.expose(), "c-secret-value");
    assert!(matches!(&s.bot, secrets::Bot::Token(t) if t.expose() == "ghp_bot"));
    assert!(
        !format!("{s:?}").contains("c-secret-value"),
        "Debug hides it"
    );

    let p = secrets::parse("GH_TOKEN=ghp_bot\n").unwrap_err();
    assert_eq!(p, vec!["INDUSTRY_OAUTH_CLIENT_SECRET: not set"]);
    let p = secrets::parse(
        "GH_TOKEN=two words-secret\nINDUSTRY_OAUTH_CLIENT_SECRET=\nnot a line secretword\n",
    )
    .unwrap_err();
    assert_eq!(p.len(), 3, "{p:?}");
    assert!(
        p.iter()
            .all(|x| !x.contains("secret") || x.starts_with("INDUSTRY")),
        "{p:?}"
    );
    assert!(!p.join("\n").contains("words-secret"));
    assert!(!p.join("\n").contains("secretword"));
}

fn app_key() -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(include_str!(
        "../../github-app/tests/fixtures/test-app-key.pem"
    ))
}

#[test]
fn the_bot_can_be_a_github_app_in_place_of_a_token() {
    let key = app_key();
    let app = format!(
        "INDUSTRY_GITHUB_APP_ID=5452597\nINDUSTRY_GITHUB_APP_INSTALLATION=174742089\n\
         INDUSTRY_GITHUB_APP_KEY={key}\n"
    );
    let s = secrets::parse(&format!("INDUSTRY_OAUTH_CLIENT_SECRET=c\n{app}")).unwrap();
    let secrets::Bot::App(c) = &s.bot else {
        panic!("an app: {:?}", s.bot)
    };
    assert_eq!((c.id, c.installation), (5452597, 174742089));
    assert!(
        !format!("{s:?}").contains(&key[..20]),
        "Debug hides the key"
    );
    let s = secrets::parse(&format!(
        "INDUSTRY_OAUTH_CLIENT_SECRET=c\nGH_TOKEN=t\n{app}"
    ))
    .unwrap();
    assert!(
        matches!(s.bot, secrets::Bot::App(_)),
        "the app wins over a token"
    );

    let p = secrets::parse("INDUSTRY_OAUTH_CLIENT_SECRET=c\n").unwrap_err();
    assert_eq!(p, ["GH_TOKEN: not set, nor INDUSTRY_GITHUB_APP_ID"]);
    let p = secrets::parse(
        "INDUSTRY_OAUTH_CLIENT_SECRET=c\nGH_TOKEN=t\nINDUSTRY_GITHUB_APP_ID=1\nINDUSTRY_GITHUB_APP_INSTALLATION=2\n",
    )
    .unwrap_err();
    assert_eq!(
        p,
        ["INDUSTRY_GITHUB_APP_ID is set and INDUSTRY_GITHUB_APP_KEY is not"]
    );
    let p = secrets::parse(
        "INDUSTRY_OAUTH_CLIENT_SECRET=c\nINDUSTRY_GITHUB_APP_ID=1\nINDUSTRY_GITHUB_APP_INSTALLATION=2\n\
         INDUSTRY_GITHUB_APP_KEY=bm90LWEta2V5\n",
    )
    .unwrap_err();
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(!p[0].contains("bm90"), "the value is never repeated: {p:?}");
}

#[test]
fn an_installation_token_is_read_and_used_for_fifty_minutes() {
    assert_eq!(
        access::installation_token_from(
            201,
            br#"{"token":"ghs_x","expires_at":"2026-10-24T12:00:00Z"}"#
        ),
        Ok("ghs_x".to_owned())
    );
    for (status, body) in [
        (
            401,
            &br#"{"message":"A JSON web token could not be decoded"}"#[..],
        ),
        (201, br#"{"token":""}"#),
        (201, br#"{"token":"a b"}"#),
        (201, b"not json"),
    ] {
        assert_eq!(
            access::installation_token_from(status, body),
            Err(Unreachable)
        );
    }
    assert!(access::fresh(1000, 1000));
    assert!(access::fresh(1000, 1000 + 50 * 60 - 1));
    assert!(!access::fresh(1000, 1000 + 50 * 60));
    assert!(
        !access::fresh(1000, 999),
        "a clock that went back makes a new one"
    );
}

#[test]
fn the_secrets_file_must_be_private_and_outside_the_repository() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("industry-front-secrets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let text = "INDUSTRY_OAUTH_CLIENT_SECRET=c\nGH_TOKEN=t\n";
    let outside = dir.join("front.env");
    let inside = repo.join("front.env");
    // Not `write_exe`: the reader checks these files' modes and never exec's
    // them, so there is no race to avoid, and the modes are the answer.
    for p in [&outside, &inside] {
        std::fs::write(p, text).unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert!(secrets::read(&outside, &repo).is_ok());
    let e = secrets::read(&inside, &repo).unwrap_err();
    assert!(e[0].contains("inside the repository"), "{e:?}");
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o640)).unwrap();
    let e = secrets::read(&outside, &repo).unwrap_err();
    assert!(e[0].contains("chmod 600"), "{e:?}");
    let e = secrets::read(&dir.join("missing.env"), &repo).unwrap_err();
    assert!(e[0].contains("missing.env"), "{e:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

// --- Encodings -----------------------------------------------------------------

#[test]
fn urls_round_trip_and_only_local_paths_are_followed() {
    let to = "https://acme.example.org/a b?x=1&y=ä";
    assert_eq!(util::decode(&util::encode(to)).as_deref(), Some(to));
    assert_eq!(
        util::param("a=1&to=%2Fx%3Fy", "to").as_deref(),
        Some("/x?y")
    );
    assert_eq!(util::param("token=a+b", "token").as_deref(), Some("a b"));
    assert_eq!(util::param("a=%zz", "a"), None);
    assert!(util::is_local_path("/"));
    assert!(util::is_local_path("/live/health.json?x=1"));
    for bad in [
        "",
        "x",
        "//evil.example",
        "/\\evil.example",
        "https://evil.example/",
        "/a\nb",
    ] {
        assert!(!util::is_local_path(bad), "{bad:?}");
    }
    assert_eq!(
        util::html("<a href=\"x\">&'"),
        "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
    );
    assert!(util::same(b"abc", b"abc"));
    assert!(!util::same(b"abc", b"abd"));
    assert!(!util::same(b"abc", b"ab"));
}
