use workshop_auth::{Person, Sites, TRADES_MAX, Trades, answers, challenge, is_challenge};

fn sites() -> Sites {
    Sites::new("http://industry.tehas".into())
}

fn signed_in(login: &str, account: &str, ends: i64) -> Person {
    Person::signed_in(login.into(), account.into(), "gho_secret".into(), ends)
}

#[test]
fn each_site_has_its_own_origin() {
    assert_eq!(sites().site(false), "http://industry.tehas");
    assert_eq!(sites().site(true), "http://chat.tehas");
    let odd = Sites::new("http://industry.tehas/".into());
    assert_eq!(odd.site(false), "http://industry.tehas");
}

#[test]
fn a_person_s_debug_holds_no_token() {
    let p = Person::new("jules".into(), "gho_secret".into());
    assert!(!format!("{p:?}").contains("gho_secret"));
}

/// The places to trade in are so many, and each that is given back is one more.
#[test]
fn the_places_to_trade_in_are_few_and_come_back() {
    let trades = Trades::default();
    for _ in 0..2 {
        let mut held: Vec<_> = (0..TRADES_MAX).map(|_| trades.place().unwrap()).collect();
        assert!(trades.place().is_none());
        // One that is refused takes nothing from the next.
        assert!(trades.place().is_none());
        drop(held.pop());
        held.push(trades.place().expect("the one that was given back"));
        assert!(trades.place().is_none());
    }
}

/// The sign-ins leave at least half of the adapter host's callers to the
/// rest of the workshop. The host's number is in its own file alone.
#[test]
fn the_sign_ins_take_at_most_half_of_the_adapter_hosts_callers() {
    let host = include_str!("../../../../vendor/tehas/console/adapter-api/src/serve.rs");
    let callers: usize = host
        .lines()
        .find_map(|l| l.strip_prefix("const MAX_CONNECTIONS: usize = "))
        .and_then(|n| n.trim_end_matches(';').parse().ok())
        .expect("the host's most callers");
    let ours = TRADES_MAX;
    assert!(ours * 2 <= callers, "{ours} of {callers}");
}

// --- Sign-in inside a frame (tehas-obeya's spec 2026-11-18-obeya.md) ----------

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
/// Its challenge, as RFC 7636 has it in appendix B.
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

#[test]
fn a_challenge_is_the_base64url_sha256_of_its_verifier() {
    assert_eq!(challenge(VERIFIER), CHALLENGE);
    assert!(is_challenge(CHALLENGE));
    for odd in [
        "",
        &CHALLENGE[1..],
        &format!("{CHALLENGE}A"),
        &format!("{CHALLENGE}="),
        &CHALLENGE.replace('-', "+"),
        // Its last two bits are none of the 256.
        &CHALLENGE.replace("cM", "cN"),
    ] {
        assert!(!is_challenge(odd), "{odd}");
    }
}

/// A verifier answers its own challenge alone, and one of another shape none.
#[test]
fn a_verifier_answers_its_own_challenge() {
    for (length, is_one) in [(42, false), (43, true), (128, true), (129, false)] {
        let verifier = "a".repeat(length);
        assert_eq!(
            answers(&verifier, &challenge(&verifier)),
            is_one,
            "{length}"
        );
    }
    let odd = VERIFIER.replace('-', "+");
    assert!(!answers(&odd, &challenge(&odd)));
    assert!(!answers(VERIFIER, &challenge(&"a".repeat(43))));
    assert!(!answers(VERIFIER, VERIFIER) && !answers(VERIFIER, ""));
}

// --- A factory's sites (spec 2026-11-08-host-bridge.md) ----------------------

fn with_a_factory() -> Sites {
    sites().with_factories(["acme-web".to_owned()])
}

#[test]
fn a_factory_site_is_one_of_workshop_on_the_landing_suffix() {
    let s = with_a_factory();
    assert_eq!(
        s.factory_site("acme-web").as_deref(),
        Some("http://acme-web.tehas")
    );
    assert_eq!(s.factory_site("acme-api"), None, "not in [workshop]");
    assert_eq!(sites().factory_site("acme-web"), None, "none given, none");
}

#[test]
fn a_host_site_is_a_sibling_of_its_factory_s_site() {
    let s = with_a_factory().with_host_sites(true);
    assert_eq!(
        s.host_site("acme-web").as_deref(),
        Some("http://acme-web-host.tehas")
    );
    assert_eq!(s.host_site("acme-api"), None, "not in [workshop]");
    assert_eq!(with_a_factory().host_site("acme-web"), None, "no host site");
    assert_eq!(s.host_factory("acme-web-host"), Some("acme-web"));
    assert_eq!(with_a_factory().host_factory("acme-web-host"), None);
    for first in [
        "acme-web",
        "acme-api-host",
        "host",
        "-host",
        "acme-web-hostx",
    ] {
        assert_eq!(s.host_factory(first), None, "{first}");
    }
}

// --- A person ----------------------------------------------------------------

/// The key is the sign-in's, not the login's: the lender knows by it whose token
/// is asked for.
#[test]
fn two_sign_ins_of_one_login_have_two_keys() {
    let [one, two] = [(), ()].map(|()| signed_in("jules", "7", i64::MAX));
    assert_ne!(one.key(), two.key());
    assert_eq!(one.key().len(), 64);
    // It is the same however often the person is looked up.
    assert_eq!(one.clone().opened().looked_up().key(), one.key());
}

/// A refusal in the five minutes before a token's end is that end. Until the
/// end itself the token is good.
#[test]
fn a_token_runs_out_five_minutes_before_it_ends() {
    let p = signed_in("jules", "7", 2_000);
    for (now, runs_out, ended) in [
        (1_699, false, false),
        (1_700, true, false),
        (1_999, true, false),
        (2_000, true, true),
        (i64::MAX, true, true),
    ] {
        assert_eq!((p.runs_out(now), p.ended(now)), (runs_out, ended), "{now}");
    }
    assert!(!signed_in("jules", "7", i64::MAX).runs_out(i64::MIN));
}

/// Shares go by the number of the account, whatever its login is, and by the login
/// where there is no number, in whatever case. A login of digits is no number.
#[test]
fn a_person_is_counted_by_the_account() {
    let counted = |login: &str, account: &str| signed_in(login, account, i64::MAX).counted_as();
    assert_eq!(counted("person-1", "7"), counted("person-2", "7"));
    assert_ne!(counted("person-1", "7"), counted("person-1", "8"));
    assert_eq!(counted("person-1", ""), counted("Person-1", ""));
    assert_ne!(counted("person-1", ""), counted("person-2", ""));
    assert_ne!(counted("7", ""), counted("person-1", "7"));
}
