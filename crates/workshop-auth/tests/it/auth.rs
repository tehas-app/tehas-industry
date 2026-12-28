use std::net::IpAddr;

use workshop_auth::{
    COOKIE, Caller, IDLE, NONCE, STATE_TTL, STATES_MAX, Sites, TRADES_EACH, TRADES_MAX, back_of,
    callback, clear_cookie, clear_nonce, form, nonce_cookie, same_origin, set_cookie, unform,
    wants_data,
};

/// The forge's sign-in page for `state` on `site`, faked as the caller
/// makes it (the workshop through tehas's identity port).
fn link(site: &str) -> impl FnOnce(&str) -> Result<String, String> + '_ {
    move |state| {
        Ok(format!(
            "https://forge.example/authorize?state={state}&back={}",
            form(&callback(site))
        ))
    }
}

fn sites() -> Sites {
    Sites {
        origin: "http://industry.tehas".into(),
    }
}

#[test]
fn each_site_has_its_own_origin_and_callback() {
    assert_eq!(sites().site(false), "http://industry.tehas");
    assert_eq!(sites().site(true), "http://chat.tehas");
    assert_eq!(
        callback("http://chat.tehas/"),
        "http://chat.tehas/auth/callback"
    );
}

#[test]
fn a_person_s_debug_holds_no_token() {
    let p = Person::new("jules".into(), "gho_secret".into());
    assert!(!format!("{p:?}").contains("gho_secret"));
}

#[test]
fn the_cookie_is_host_only_and_http_only() {
    // A Domain on a one-label name such as tehas is refused by browsers, and
    // where it is taken it reaches every factory's dashboard under the name.
    let id = "a".repeat(64);
    let c = set_cookie("http://industry.tehas", &id);
    assert!(c.starts_with(&format!("{COOKIE}={id}; ")), "{c}");
    assert!(c.contains("HttpOnly") && c.contains("SameSite=Lax") && c.contains("Path=/"));
    assert!(!c.contains("Domain"), "{c}");
    assert!(c.contains(&format!("Max-Age={IDLE}")));
    assert!(!c.contains("Secure"), "http has no Secure cookie");
    assert!(set_cookie("https://industry.example.org:8443", &id).contains("Secure"));
    assert!(!set_cookie("https://industry.example.org", &id).contains("Domain"));
    assert!(clear_cookie("http://industry.tehas").contains("Max-Age=0"));
}

#[test]
fn the_nonce_cookie_goes_to_the_sign_in_s_paths_only() {
    let c = nonce_cookie("http://chat.tehas", "n1");
    assert!(
        c.starts_with(&format!("{NONCE}=n1; Path=/auth; HttpOnly; SameSite=Lax")),
        "{c}"
    );
    assert!(c.contains(&format!("Max-Age={STATE_TTL}")));
    assert!(!c.contains("Domain"));
    assert!(clear_nonce("http://chat.tehas").contains("Max-Age=0"));
}

#[test]
fn only_our_cookie_is_read() {
    let a = auth();
    let id = a.session_for(jules(), 1_000).unwrap();
    let who = |header: &str| a.person(Some(header), 1_001).map(|p| p.login);
    let ours = format!("x=1; {COOKIE}={id}; y=2");
    assert_eq!(who(&ours).as_deref(), Some("jules"));
    assert_eq!(who("x=1"), None);
    assert_eq!(who(&format!("x{COOKIE}={id}")), None);
    assert_eq!(who(&format!("{COOKIE}=short")), None);
    assert_eq!(who(&format!("{COOKIE}={}", "z".repeat(64))), None);
}

#[test]
fn back_is_a_path_on_the_same_site_only() {
    assert_eq!(back_of(Some("/factory/acme")), "/factory/acme");
    for bad in [
        "//evil.example/x",
        "https://evil.example/",
        "/a\\b",
        "x",
        "/a b",
        "",
    ] {
        assert_eq!(back_of(Some(bad)), "/", "{bad}");
    }
    assert_eq!(back_of(None), "/");
}

#[test]
fn sign_out_takes_the_site_s_own_origin_only() {
    assert!(same_origin(Some("http://chat.tehas"), "http://chat.tehas"));
    assert!(!same_origin(
        Some("http://evil.example"),
        "http://chat.tehas"
    ));
    assert!(!same_origin(
        Some("http://industry.tehas"),
        "http://chat.tehas"
    ));
    assert!(!same_origin(None, "http://chat.tehas"));
}

#[test]
fn data_answers_401_and_pages_the_sign_in() {
    for p in [
        "/usage.json",
        "/live",
        "/factory/acme/usage.json",
        "/factory/acme/live",
        "/api/factories",
        "/api/acme/events",
        "/api/ticket/7",
        "/api/ticket/7/events",
    ] {
        assert!(wants_data(p), "{p}");
    }
    for p in ["/", "/factory/acme", "/host/ticket/7"] {
        assert!(!wants_data(p), "{p}");
    }
}

#[test]
fn a_query_value_goes_and_comes_back() {
    for s in ["/factory/acme-web", "/a?b=c&d", "ä ö"] {
        assert_eq!(unform(&form(s)).as_deref(), Some(s));
    }
    assert_eq!(unform("%zz"), None);
}

#[test]
fn a_flood_of_starts_drops_the_oldest_and_locks_no_one_out() {
    let auth = Auth::new(sites());
    let site = sites().site(false);
    for _ in 0..STATES_MAX + 50 {
        auth.start(&site, "/", 1_000, None, link(&site)).unwrap();
    }
    assert_eq!(auth.pending(), STATES_MAX);
    // A real person's start still goes through, after the flood.
    assert!(auth.start(&site, "/", 1_100, None, link(&site)).is_ok());
    assert_eq!(auth.pending(), STATES_MAX);
    // Expired starts are swept before any is dropped.
    auth.start(&site, "/", 1_100 + STATE_TTL + 1, None, link(&site))
        .unwrap();
    assert_eq!(auth.pending(), 1);
}

/// The address `ip` as the one a sign-in counts under.
fn from(ip: &str) -> Option<Caller> {
    Some(ip.parse::<IpAddr>().unwrap().into())
}

/// A sign-in begun at `now` for `who`: its state and its browser's cookie.
fn begun(auth: &Auth, now: i64, who: Option<Caller>) -> (String, String) {
    let site = sites().site(false);
    let s = auth.start(&site, "/", now, who, link(&site)).unwrap();
    let state = s.url.split("state=").nth(1).unwrap();
    let state = state.split('&').next().unwrap().to_owned();
    (state, format!("{NONCE}={}", s.nonce))
}

/// Whether the sign-in can still be finished, which ends it.
fn finishes(auth: &Auth, (state, cookie): &(String, String)) -> bool {
    let site = sites().site(false);
    auth.finish(&site, "good", state, Some(cookie), 1_000)
        .is_ok()
}

#[test]
fn an_address_that_begins_many_sign_ins_drops_its_own() {
    let auth = Auth::new(sites());
    let early = begun(&auth, 999, from("203.0.113.7"));
    let unnamed = begun(&auth, 999, None);
    for _ in 0..2 * STATES_MAX {
        begun(&auth, 1_000, from("203.0.113.8"));
    }
    assert_eq!(auth.pending(), STATES_MAX);
    assert!(finishes(&auth, &early));
    assert!(finishes(&auth, &unnamed));
}

/// Where the host's proxy names no one, a caller may write any address. The
/// people without one keep their sign-ins as long as they always did.
#[test]
fn many_addresses_of_one_start_each_drop_the_oldest_of_all() {
    let auth = Auth::new(sites());
    let ours: Vec<_> = (0..3).map(|_| begun(&auth, 999, None)).collect();
    let mut last = u32::from(std::net::Ipv4Addr::new(198, 51, 100, 0));
    let mut far = |now| {
        last += 1;
        begun(&auth, now, Some(IpAddr::V4(last.into()).into()))
    };
    let first = far(998);
    for _ in 0..STATES_MAX - 4 {
        far(1_000);
    }
    assert_eq!(auth.pending(), STATES_MAX);
    far(1_000);
    assert!(!finishes(&auth, &first));
    assert!(ours.iter().all(|s| finishes(&auth, s)));
}

/// A person who begins on the chat holds two, the chat's ask and the
/// landing site's own. A table full of single addresses pushes them out in
/// their turn and no sooner, as if no address were known.
#[test]
fn the_few_sign_ins_of_one_person_go_in_their_turn() {
    for known in [true, false] {
        let auth = Auth::new(sites());
        let mut last = u32::from(std::net::Ipv4Addr::new(198, 51, 100, 0));
        let mut far = |now| {
            last += 1;
            let who = Some(IpAddr::V4(last.into()).into());
            begun(&auth, now, who.filter(|_| known))
        };
        let before = far(997);
        let person = from("203.0.113.7").filter(|_| known);
        let two = [begun(&auth, 998, person), begun(&auth, 999, person)];
        for _ in 0..STATES_MAX - 2 {
            far(1_000);
        }
        assert_eq!(auth.pending(), STATES_MAX);
        assert!(!finishes(&auth, &before), "{known}");
        assert!(two.iter().all(|s| finishes(&auth, s)), "{known}");
    }
}

/// Two addresses that hold as many: the one with the oldest sign-in makes
/// room, whichever began last.
#[test]
fn of_two_addresses_alike_the_oldest_sign_in_goes() {
    for (first, second) in [
        ("203.0.113.7", "203.0.113.8"),
        ("203.0.113.8", "203.0.113.7"),
    ] {
        let auth = Auth::new(sites());
        let oldest = begun(&auth, 997, from(first));
        let next = begun(&auth, 998, from(second));
        for _ in 0..STATES_MAX / 2 - 1 {
            begun(&auth, 999, from(second));
        }
        for _ in 0..STATES_MAX / 2 - 1 {
            begun(&auth, 1_000, from(first));
        }
        assert_eq!(auth.pending(), STATES_MAX);
        begun(&auth, 1_000, from("203.0.113.9"));
        assert!(!finishes(&auth, &oldest), "{first}");
        assert!(finishes(&auth, &next), "{second}");
    }
}

/// Those without an address are many people: a full table drops the oldest
/// of all for them, and not the few of one address.
#[test]
fn sign_ins_without_an_address_drop_the_oldest_of_all() {
    let auth = Auth::new(sites());
    let first = begun(&auth, 998, None);
    let few: Vec<_> = (0..2)
        .map(|_| begun(&auth, 999, from("203.0.113.7")))
        .collect();
    for _ in 0..STATES_MAX - 2 {
        begun(&auth, 1_000, None);
    }
    assert_eq!(auth.pending(), STATES_MAX);
    assert!(!finishes(&auth, &first));
    assert!(few.iter().all(|s| finishes(&auth, s)));
}

#[test]
fn an_address_has_its_share_of_the_places_to_trade_in() {
    let auth = Auth::new(sites());
    let a = from("203.0.113.7");
    let mut held: Vec<_> = (0..TRADES_EACH).map(|_| auth.trade(a).unwrap()).collect();
    assert!(auth.trade(a).is_none());
    // Another's place given back is none of its own.
    drop(auth.trade(from("203.0.113.8")).unwrap());
    assert!(auth.trade(a).is_none());
    held.push(auth.trade(from("203.0.113.8")).unwrap());
    // One of its own given back is one more for it.
    drop(held.remove(0));
    held.push(auth.trade(a).unwrap());
    assert!(auth.trade(a).is_none());
    // Without an address there is the common bound alone.
    while let Some(place) = auth.trade(None) {
        held.push(place);
    }
    assert_eq!(held.len(), TRADES_MAX);
    assert!(auth.trade(from("203.0.113.9")).is_none());
    drop(held);
    assert!(auth.trade(a).is_some());
}

#[test]
fn an_ipv6_address_counts_by_its_64() {
    let one = from("2001:db8:0:1::7");
    assert_eq!(one, from("2001:db8:0:1:ffff::8"));
    assert_ne!(one, from("2001:db8:0:2::7"));
    assert_eq!(from("::ffff:203.0.113.7"), from("203.0.113.7"));
    assert_ne!(from("203.0.113.7"), from("203.0.113.8"));
}

// --- The forge's side, which the caller trades the code with -----------------

/// A sign-in started on the landing site: its state, and the browser's
/// cookie that holds its nonce.
fn started(a: &Auth) -> (String, String) {
    let s = a
        .start(
            "http://industry.tehas",
            "/acme-web",
            1_000,
            None,
            link("http://industry.tehas"),
        )
        .unwrap();
    let state = s.url.split("state=").nth(1).unwrap();
    let state = state[..state.find('&').unwrap()].to_owned();
    (state, format!("{NONCE}={}", s.nonce))
}

#[test]
fn a_sign_in_s_code_comes_back_for_the_caller_to_trade() {
    let a = Auth::new(sites());
    let (state, nonce) = started(&a);
    let f = a
        .finish("http://industry.tehas", "good", &state, Some(&nonce), 1_001)
        .unwrap();
    assert_eq!((f.code.as_str(), f.path.as_str()), ("good", "/acme-web"));
    assert!(
        !format!("{f:?}").contains("good"),
        "the code is no log line"
    );
    let id = a
        .open_session(Person::new("jules".into(), "gho_secret".into()), 1_001)
        .unwrap();
    let p = a.person(Some(&format!("{COOKIE}={id}")), 1_002).unwrap();
    assert_eq!((p.login.as_str(), p.token()), ("jules", "gho_secret"));
    assert!(
        a.finish("http://industry.tehas", "good", &state, Some(&nonce), 1_003)
            .is_err(),
        "a state is used once"
    );
}

#[test]
fn a_link_the_caller_cannot_make_starts_no_sign_in() {
    let a = Auth::new(sites());
    let e = a
        .start("http://industry.tehas", "/", 1_000, None, |_| {
            Err("no sign-in here".to_owned())
        })
        .unwrap_err();
    assert_eq!(e, "no sign-in here");
    assert_eq!(a.pending(), 0, "its state is not kept");
}

#[test]
fn nothing_is_traded_for_a_code_of_another_shape_or_a_state_not_ours() {
    let a = Auth::new(sites());
    let (state, nonce) = started(&a);
    let e = a
        .finish(
            "http://industry.tehas",
            "go od",
            &state,
            Some(&nonce),
            1_001,
        )
        .unwrap_err();
    assert_eq!(e, "the sign-in's answer holds no code");
    let (state, nonce) = started(&a);
    assert!(
        a.finish("http://chat.tehas", "good", &state, Some(&nonce), 1_001)
            .is_err(),
        "another site's state"
    );
    let (state, _) = started(&a);
    assert!(
        a.finish("http://industry.tehas", "good", &state, None, 1_001)
            .is_err(),
        "no nonce"
    );
}

// --- Sign-in inside a frame (tehas-obeya's spec 2026-11-18-obeya.md) ----------

use workshop_auth::{Auth, HANDOFF_TTL, Person, Seat, answers, challenge};

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

fn auth() -> Auth {
    Auth::new(sites())
}

fn jules() -> Person {
    Person::new("jules".into(), "gho_secret".into())
}

#[test]
fn a_challenge_is_the_base64url_sha256_of_its_verifier() {
    // RFC 7636, appendix B.
    assert_eq!(
        challenge(VERIFIER),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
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

/// Jules, signed in on the landing site.
fn signed(a: &Auth) -> Person {
    let p = jules();
    a.session_for(p.clone(), 1_000).unwrap();
    p
}

/// A code goes with the sign-in it was made in, also one made as that ended.
#[test]
fn a_frame_code_needs_its_sign_in() {
    let a = auth();
    let p = jules();
    let challenge = challenge(VERIFIER);
    let landing = a.session_for(p.clone(), 1_000).unwrap();
    signed(&a);
    a.sign_out(Some(&format!("{COOKIE}={landing}")), 1_000);
    let code = a.frame_code(Seat::Obeya, &p, &challenge, 1_000).unwrap();
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001), None);
}

#[test]
fn a_frame_code_is_used_once() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &signed(&a), &challenge(VERIFIER), 1_000)
        .unwrap();
    let id = a
        .frame_take(Seat::Obeya, &code, VERIFIER, 1_010)
        .expect("a frame session");
    assert_eq!(
        a.frame_person(Seat::Obeya, &id, 1_020).unwrap().login,
        "jules"
    );
    assert_eq!(
        a.frame_person(Seat::Obeya, &id, 1_020).unwrap().token(),
        "gho_secret"
    );
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_011), None);
}

/// A code and a session are of one annex. Another's, by its name, takes
/// neither: it cannot trade or spend the code, read who the person is, see that the
/// session lives or end it.
#[test]
fn a_frame_is_of_one_annex() {
    let a = auth();
    let person = signed(&a);
    let (mine, other) = (Seat::Annex("crane"), Seat::Annex("hoist"));
    for (mine, other) in [(mine, other), (Seat::Obeya, mine), (mine, Seat::Obeya)] {
        let code = a.frame_code(mine, &person, &challenge(VERIFIER), 1_000);
        let code = code.unwrap();
        assert_eq!(a.frame_take(other, &code, VERIFIER, 1_001), None);
        // Nor does its try spend the code.
        let id = a.frame_take(mine, &code, VERIFIER, 1_001).unwrap();
        assert!(a.frame_person(other, &id, 1_002).is_none());
        assert!(!a.frame_alive(other, &id, 1_002));
        assert!(!a.frame_end(other, &id, 1_002));
        assert!(a.frame_alive(mine, &id, 1_002));
        assert_eq!(a.frame_person(mine, &id, 1_002).unwrap().login, "jules");
        assert!(a.frame_end(mine, &id, 1_002));
        assert!(!a.frame_alive(mine, &id, 1_002));
    }
}

/// A person's sign-out ends their session at every annex, and nobody else's.
#[test]
fn a_sign_out_ends_the_persons_frames_at_every_annex() {
    let a = auth();
    let other = Person::signed_in("ada".into(), "2".into(), "gho_other".into(), i64::MAX);
    let person = jules();
    let session = a.session_for(person.clone(), 1_000).unwrap();
    a.session_for(other.clone(), 1_000).unwrap();
    let open = |seat, who: &Person| {
        let code = a.frame_code(seat, who, &challenge(VERIFIER), 1_000);
        a.frame_take(seat, &code.unwrap(), VERIFIER, 1_000).unwrap()
    };
    let seats = [Seat::Obeya, Seat::Annex("crane")];
    let ids = seats.map(|s| (s, open(s, &person), open(s, &other)));
    a.sign_out(Some(&format!("{COOKIE}={session}")), 1_001);
    for (seat, gone, kept) in &ids {
        assert!(!a.frame_alive(*seat, gone, 1_001));
        assert!(a.frame_alive(*seat, kept, 1_001));
    }
}

/// A refused token ends the person's sessions and frames up to the question it
/// was refused at. What was made since stays.
#[test]
fn a_refused_token_ends_what_was_there_when_it_was_asked() {
    let a = auth();
    let person = |login: &str| {
        let account = login.to_lowercase();
        Person::signed_in(login.into(), account, "gho_made_up".into(), i64::MAX)
    };
    let open = |login: &str| {
        let id = a.open_session(person(login), 1_000).unwrap();
        format!("{COOKIE}={id}")
    };
    let lives = |cookie: &str| a.person(Some(cookie), 1_001);
    let framed = |cookie: &str| {
        let who = lives(cookie).unwrap();
        let code = a.frame_code(Seat::Obeya, &who, &challenge(VERIFIER), 1_000);
        a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, 1_000)
            .unwrap()
    };
    let shows = |id: &str| a.frame_alive(Seat::Obeya, id, 1_001);

    let (asks, beside, other) = (open("jules"), open("Jules"), open("ada"));
    let frame = framed(&beside);
    let asked = lives(&asks).unwrap();
    let newer = open("jules");
    let new_frame = framed(&newer);
    a.end_sign_in(&asked, 1_001);
    assert!(lives(&asks).is_none() && lives(&beside).is_none() && !shows(&frame));
    assert!(lives(&newer).is_some() && shows(&new_frame) && lives(&other).is_some());

    // Of a person nobody looked up it is not known when the question began.
    let unknown = person("ada");
    let id = a.open_session(unknown.clone(), 1_000).unwrap();
    let after = open("ada");
    a.end_sign_in(&unknown, 1_001);
    let its = format!("{COOKIE}={id}");
    assert!([&other, &its, &after].iter().all(|s| lives(s).is_none()));
}

/// Obeya's seat is the one of its name, however it is written.
#[test]
fn obeyas_seat_is_the_one_of_its_name() {
    let a = auth();
    let person = signed(&a);
    let named = Seat::Annex(settings::view::annex::NAME);
    for (made, asked) in [(Seat::Obeya, named), (named, Seat::Obeya)] {
        let code = a.frame_code(made, &person, &challenge(VERIFIER), 1_000);
        let id = a.frame_take(asked, &code.unwrap(), VERIFIER, 1_001);
        assert!(a.frame_end(made, &id.unwrap(), 1_001));
    }
}

/// The room for codes under way is each program's own: one annex's flood
/// drops its own oldest, leaves another's code to be taken, and takes none
/// of the room for the next ones there.
#[test]
fn a_flood_of_one_programs_frame_codes_leaves_anothers() {
    let a = auth();
    let person = signed(&a);
    let code = |seat, at| {
        a.frame_code(seat, &person, &challenge(VERIFIER), at)
            .unwrap()
    };
    // The oldest of all is Obeya's.
    let obeyas = code(Seat::Obeya, 999);
    let first = code(Seat::Annex("plant-a"), 1_000);
    for _ in 0..workshop_auth::STATES_MAX {
        code(Seat::Annex("plant-a"), 1_001);
    }
    assert!(
        a.frame_take(Seat::Obeya, &obeyas, VERIFIER, 1_002)
            .is_some()
    );
    let taken = a.frame_take(Seat::Annex("plant-a"), &first, VERIFIER, 1_002);
    assert_eq!(taken, None, "a full room drops its oldest");
    // Two people who sign in at Obeya at once during the flood.
    let both = [1_002, 1_003].map(|at| code(Seat::Obeya, at));
    for c in both {
        assert!(a.frame_take(Seat::Obeya, &c, VERIFIER, 1_004).is_some());
    }
}

#[test]
fn a_frame_code_needs_its_verifier() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &signed(&a), &challenge(VERIFIER), 1_000)
        .unwrap();
    let other = "x".repeat(43);
    assert_eq!(a.frame_take(Seat::Obeya, &code, &other, 1_001), None);
    // A wrong verifier uses the code up: no one gets to guess twice.
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_002), None);
    // A verifier too short to be one is refused, even with its own challenge.
    let short = "abc";
    let code = a
        .frame_code(Seat::Obeya, &signed(&a), &challenge(short), 1_000)
        .unwrap();
    assert_eq!(a.frame_take(Seat::Obeya, &code, short, 1_001), None);
    assert_eq!(
        a.frame_take(Seat::Obeya, "not-a-code", VERIFIER, 1_001),
        None
    );
}

#[test]
fn a_frame_code_is_dead_after_a_minute() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &signed(&a), &challenge(VERIFIER), 1_000)
        .unwrap();
    assert_eq!(
        a.frame_take(Seat::Obeya, &code, VERIFIER, 1_000 + HANDOFF_TTL + 1),
        None
    );
    let code = a
        .frame_code(Seat::Obeya, &signed(&a), &challenge(VERIFIER), 1_000)
        .unwrap();
    assert!(
        a.frame_take(Seat::Obeya, &code, VERIFIER, 1_000 + HANDOFF_TTL)
            .is_some()
    );
}

#[test]
fn a_frame_session_ends_when_idle() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &signed(&a), &challenge(VERIFIER), 1_000)
        .unwrap();
    let id = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_000).unwrap();
    assert!(a.frame_person(Seat::Obeya, &id, 1_000 + IDLE).is_some());
    assert!(
        a.frame_person(Seat::Obeya, &id, 1_000 + 2 * IDLE + 1)
            .is_none()
    );
    assert!(a.frame_person(Seat::Obeya, "nope", 1_000).is_none());
}

#[test]
fn sign_out_ends_frame_sessions() {
    let a = auth();
    let p = jules();
    let landing = a.session_for(p.clone(), 1_000).unwrap();
    let code = a
        .frame_code(Seat::Obeya, &p, &challenge(VERIFIER), 1_000)
        .unwrap();
    let frame = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001).unwrap();
    let other = signed_in("someone", "gho_other", i64::MAX);
    a.session_for(other.clone(), 1_000).unwrap();
    let code = a
        .frame_code(Seat::Obeya, &other, &challenge(VERIFIER), 1_000)
        .unwrap();
    let theirs = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001).unwrap();
    a.sign_out(Some(&format!("{COOKIE}={landing}")), 1_000);
    assert!(a.frame_person(Seat::Obeya, &frame, 1_002).is_none());
    assert!(a.frame_person(Seat::Obeya, &theirs, 1_002).is_some());
    assert!(
        a.person(Some(&format!("{COOKIE}={landing}")), 1_002)
            .is_none()
    );
}

#[test]
fn a_frame_session_is_no_cookie_session() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &signed(&a), &challenge(VERIFIER), 1_000)
        .unwrap();
    let frame = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001).unwrap();
    assert!(
        a.person(Some(&format!("{COOKIE}={frame}")), 1_002)
            .is_none()
    );
}

// --- A factory site (spec 2026-11-08-host-bridge.md) -------------------------

fn with_sites() -> Auth {
    auth().with_factories(["acme-web".to_owned()])
}

#[test]
fn a_factory_site_is_one_of_workshop_on_the_landing_suffix() {
    let a = with_sites();
    assert_eq!(
        a.factory_site("acme-web").as_deref(),
        Some("http://acme-web.tehas")
    );
    assert_eq!(a.factory_site("acme-api"), None, "not in [workshop]");
    assert_eq!(auth().factory_site("acme-web"), None, "none given, none");
}

#[test]
fn only_the_chat_and_host_sites_may_ask_for_a_hand_off() {
    let a = with_sites().with_host_sites(true);
    for site in ["http://chat.tehas", "http://acme-web-host.tehas"] {
        let s = a.ask(site, "/x", 1_000, None).unwrap();
        assert!(
            s.url.starts_with("http://industry.tehas/auth/pass?state="),
            "{}",
            s.url
        );
    }
    // A factory's own site holds no session, so it asks for none (#816).
    for site in [
        "http://acme-web.tehas",
        "http://industry.tehas",
        "http://acme-api.tehas",
        "http://acme-api-host.tehas",
        "http://acme-web.evil.example",
        "https://acme-web-host.tehas",
        "http://acme-web-host.tehas.evil",
        "http://evil.example",
        "",
    ] {
        assert!(a.ask(site, "/x", 1_000, None).is_err(), "{site}");
    }
    // Without a label there is no host site to ask either.
    assert!(
        with_sites()
            .ask("http://acme-web.tehas", "/x", 1_000, None)
            .is_err()
    );
}

/// The state in a hand-off's URL.
fn state_of(url: &str) -> &str {
    url.split("state=").nth(1).unwrap()
}

#[test]
fn the_chat_s_hand_off_is_as_before() {
    let a = with_sites();
    let landing = a.session_for(jules(), 1_000).unwrap();
    let cookie = format!("{COOKIE}={landing}");
    let asked = a
        .ask("http://chat.tehas", "/acme-web/ticket/7", 1_000, None)
        .unwrap();
    let to = a
        .pass(state_of(&asked.url), Some(&cookie), 1_001)
        .unwrap()
        .unwrap();
    assert!(to.starts_with("http://chat.tehas/auth/take?code="), "{to}");
    let code = to.split("code=").nth(1).unwrap();
    let nonce = format!("{NONCE}={}", asked.nonce);
    assert!(
        a.take("http://acme-web.tehas", code, Some(&nonce), 1_002)
            .is_err(),
        "a factory site takes no code the chat asked for"
    );
}

#[test]
fn a_github_sign_in_s_state_is_no_hand_off() {
    let a = with_sites();
    let landing = a.session_for(jules(), 1_000).unwrap();
    let started = a
        .start(
            "http://industry.tehas",
            "/",
            1_000,
            None,
            link("http://industry.tehas"),
        )
        .unwrap();
    let state = started.url.split("state=").nth(1).unwrap();
    let state = &state[..state.find('&').unwrap()];
    assert!(
        a.pass(state, Some(&format!("{COOKIE}={landing}")), 1_001)
            .is_err()
    );
}

// --- The host site (spec 2026-11-08-host-bridge.md, "The host site") ---------

use workshop_auth::{HOST_COOKIE, HOST_NONCE, cookie_names};

fn with_host_sites() -> Auth {
    with_sites().with_host_sites(true)
}

#[test]
fn a_host_site_is_a_sibling_of_its_factory_s_site() {
    let a = with_host_sites();
    assert_eq!(
        a.host_site("acme-web").as_deref(),
        Some("http://acme-web-host.tehas")
    );
    assert_eq!(a.host_site("acme-api"), None, "not in [workshop]");
    assert_eq!(with_sites().host_site("acme-web"), None, "no label, none");
    assert_eq!(a.host_factory("acme-web-host"), Some("acme-web"));
    for first in [
        "acme-web",
        "acme-api-host",
        "host",
        "-host",
        "acme-web-hostx",
    ] {
        assert_eq!(a.host_factory(first), None, "{first}");
    }
}

#[test]
fn each_site_s_cookies_take_the_host_prefix_on_https() {
    let id = "a".repeat(64);
    assert_eq!(
        cookie_names("https://acme-web-host.example.org"),
        (HOST_COOKIE, HOST_NONCE)
    );
    for first in ["industry", "chat", "acme-web-host"] {
        let https = format!("https://{first}.example.org");
        assert_eq!(cookie_names(&https), (HOST_COOKIE, HOST_NONCE));
        let http = format!("http://{first}.tehas");
        assert_eq!(cookie_names(&http), (COOKIE, NONCE));
    }
    assert_eq!(HOST_COOKIE, "__Host-industry_session");
    let c = set_cookie("https://acme-web-host.example.org", &id);
    assert!(
        c.starts_with(&format!(
            "{HOST_COOKIE}={id}; Path=/; HttpOnly; SameSite=Lax"
        )) && c.ends_with("; Secure")
            && !c.contains("Domain"),
        "{c}"
    );
    let n = nonce_cookie("https://acme-web-host.example.org", "n1");
    assert!(
        n.starts_with(&format!("{HOST_NONCE}=n1; Path=/;")) && n.contains("Secure"),
        "{n}"
    );
    let site = "https://acme-web-host.example.org";
    assert!(clear_cookie(site).starts_with(&format!("{HOST_COOKIE}=;")));
    assert!(clear_nonce(site).contains("Max-Age=0"));
    let c = set_cookie("http://acme-web-host.tehas", &id);
    assert!(
        c.starts_with(&format!("{COOKIE}={id}; Path=/;")) && !c.contains("Secure"),
        "{c}"
    );
}

#[test]
fn with_host_sites_only_a_host_site_and_the_chat_ask_for_a_hand_off() {
    let a = with_host_sites();
    for site in ["http://chat.tehas", "http://acme-web-host.tehas"] {
        assert!(a.ask(site, "/x", 1_000, None).is_ok(), "{site}");
    }
    for site in [
        "http://acme-web.tehas",
        "http://acme-api-host.tehas",
        "https://acme-web-host.tehas",
        "http://acme-web-host.tehas.evil",
    ] {
        assert!(a.ask(site, "/x", 1_000, None).is_err(), "{site}");
    }
}

#[test]
fn an_https_host_site_reads_its_prefixed_cookie_alone() {
    let mut o = sites();
    o.origin = "https://industry.example.org".into();
    let a = Auth::new(o)
        .with_factories(["acme-web".to_owned()])
        .with_host_sites(true);
    let site = "https://acme-web-host.example.org";
    let landing = a.session_for(jules(), 1_000).unwrap();
    let asked = a.ask(site, "/ticket/7", 1_000, None).unwrap();
    let to = a
        .pass(
            state_of(&asked.url),
            Some(&format!("{HOST_COOKIE}={landing}")),
            1_001,
        )
        .unwrap()
        .unwrap();
    let code = to
        .strip_prefix("https://acme-web-host.example.org/auth/take?code=")
        .unwrap_or_else(|| panic!("{to}"));
    // The nonce without the prefix, as another name could set it, is none.
    let plain = format!("{NONCE}={}", asked.nonce);
    assert!(a.take(site, code, Some(&plain), 1_002).is_err());
    let asked = a.ask(site, "/ticket/7", 1_000, None).unwrap();
    let to = a
        .pass(
            state_of(&asked.url),
            Some(&format!("{HOST_COOKIE}={landing}")),
            1_001,
        )
        .unwrap()
        .unwrap();
    let code = to.split("code=").nth(1).unwrap();
    let nonce = format!("{HOST_NONCE}={}", asked.nonce);
    let (id, back) = a.take(site, code, Some(&nonce), 1_002).unwrap();
    assert_eq!(back, "/ticket/7");
    assert!(
        a.person_at(site, Some(&format!("{COOKIE}={id}")), 1_003)
            .is_none()
    );
    let mine = format!("{HOST_COOKIE}={id}");
    assert_eq!(
        a.person_at(site, Some(&mine), 1_003).unwrap().login,
        "jules"
    );
    a.sign_out_at(site, Some(&mine), 1_000);
    assert!(a.person_at(site, Some(&mine), 1_004).is_none());
}

// --- The id source (IND-G10 S8) ------------------------------------------

use std::sync::atomic::{AtomicU32, Ordering};
use workshop_auth::{IdSource, NoId};

/// The id `n` takes in the shape the rules keep: 64 lowercase hex
/// characters, so a cookie holding one reads back.
fn hid(n: u32) -> String {
    format!("{n:064x}")
}

/// A source that counts, so the states, nonces, codes and session ids of a
/// flow are known to the test.
#[derive(Default)]
struct Counting(AtomicU32);

impl IdSource for Counting {
    fn next_id(&self) -> Result<String, NoId> {
        Ok(hid(self.0.fetch_add(1, Ordering::Relaxed)))
    }
}

/// A source that has none.
struct NoIds;

impl IdSource for NoIds {
    fn next_id(&self) -> Result<String, NoId> {
        Err(NoId("no ids left".to_owned()))
    }
}

#[test]
fn a_sign_in_walks_on_ids_from_the_source_it_was_given() {
    let a = Auth::new(sites()).with_ids(Counting::default());
    let site = sites().site(false);
    let s = a
        .start(&site, "/acme-web", 1_000, None, link(&site))
        .unwrap();
    assert!(s.url.contains(&format!("state={}", hid(0))), "{}", s.url);
    assert_eq!(s.nonce, hid(1));
    let f = a
        .finish(
            &site,
            "good",
            &hid(0),
            Some(&format!("{NONCE}={}", s.nonce)),
            1_001,
        )
        .unwrap();
    assert_eq!((f.code.as_str(), f.path.as_str()), ("good", "/acme-web"));
    let landing = a.open_session(jules(), 1_002).unwrap();
    assert_eq!(landing, hid(2));
    assert_eq!(
        a.person(Some(&format!("{COOKIE}={landing}")), 1_003)
            .unwrap()
            .login,
        "jules"
    );
}

#[test]
fn a_hand_off_and_a_frame_walk_on_counting_ids() {
    let a = Auth::new(sites())
        .with_ids(Counting::default())
        .with_factories(["acme-web".to_owned()]);
    let person = jules();
    let landing = a.session_for(person.clone(), 1_000).unwrap();
    assert_eq!(landing, hid(0));
    let asked = a
        .ask("http://chat.tehas", "/acme-web/ticket/7", 1_000, None)
        .unwrap();
    assert_eq!(state_of(&asked.url), hid(1));
    assert_eq!(asked.nonce, hid(2));
    let to = a
        .pass(
            state_of(&asked.url),
            Some(&format!("{COOKIE}={landing}")),
            1_001,
        )
        .unwrap()
        .unwrap();
    let code = to.split("code=").nth(1).unwrap();
    assert_eq!(code, hid(3));
    let (chat, back) = a
        .take(
            "http://chat.tehas",
            code,
            Some(&format!("{NONCE}={}", asked.nonce)),
            1_002,
        )
        .unwrap();
    assert_eq!(chat, hid(4));
    assert_eq!(back, "/acme-web/ticket/7");
    let code = a
        .frame_code(Seat::Obeya, &person, &challenge(VERIFIER), 1_003)
        .unwrap();
    assert_eq!(code, hid(5));
    let frame = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_004).unwrap();
    assert_eq!(frame, hid(6));
    assert_eq!(
        a.frame_person(Seat::Obeya, &frame, 1_005).unwrap().login,
        "jules"
    );
}

#[test]
fn a_source_without_ids_stops_the_flows_that_need_one() {
    let a = Auth::new(sites()).with_ids(NoIds);
    let site = sites().site(false);
    assert_eq!(
        a.start(&site, "/", 1_000, None, link(&site)).unwrap_err(),
        "no ids left"
    );
    assert_eq!(a.pending(), 0, "no state was kept");
    assert_eq!(
        a.ask("http://chat.tehas", "/x", 1_000, None).unwrap_err(),
        "no ids left"
    );
    assert!(a.session_for(jules(), 1_000).is_err());
    assert_eq!(
        a.frame_code(Seat::Obeya, &jules(), "c", 1_000).unwrap_err(),
        "no ids left"
    );
}

/// A source that counts, as [`Counting`] does, and has only so many ids.
struct Few(AtomicU32, u32);

impl IdSource for Few {
    fn next_id(&self) -> Result<String, NoId> {
        match self.0.fetch_add(1, Ordering::Relaxed) {
            n if n < self.1 => Ok(hid(n)),
            _ => Err(NoId("no ids left".to_owned())),
        }
    }
}

/// Each flow that draws an id stops at the draw that fails, and keeps
/// nothing under an id it did not get. What was used up by then stays used.
#[test]
fn a_source_that_runs_out_stops_each_flow_and_keeps_nothing() {
    let few = |n| {
        Auth::new(sites())
            .with_ids(Few(AtomicU32::new(0), n))
            .with_factories(["acme-web".to_owned()])
    };
    let site = sites().site(false);
    let none = "no ids left";
    let chat = "http://chat.tehas";

    // The state is drawn and the nonce is not.
    let a = few(1);
    assert_eq!(
        a.start(&site, "/", 1_000, None, link(&site)).unwrap_err(),
        none
    );
    assert_eq!(a.pending(), 0, "no state was kept");
    let a = few(1);
    assert_eq!(a.ask(chat, "/acme-web", 1_000, None).unwrap_err(), none);
    assert_eq!(a.pending(), 0, "no state was kept");

    // `pass` has no code to give: the session, the state and the nonce took
    // the three ids. The state is used up.
    let a = few(3);
    let landing = a.session_for(jules(), 1_000).unwrap();
    let cookie = format!("{COOKIE}={landing}");
    let asked = a.ask(chat, "/acme-web/ticket/7", 1_000, None).unwrap();
    let state = state_of(&asked.url);
    assert_eq!(a.pass(state, Some(&cookie), 1_001).unwrap_err(), none);
    assert_ne!(a.pass(state, Some(&cookie), 1_001).unwrap_err(), none);

    // `take` has no session to open. The code is used up.
    let a = few(4);
    let landing = a.session_for(jules(), 1_000).unwrap();
    let cookie = format!("{COOKIE}={landing}");
    let asked = a.ask(chat, "/acme-web/ticket/7", 1_000, None).unwrap();
    let to = a
        .pass(state_of(&asked.url), Some(&cookie), 1_001)
        .unwrap()
        .unwrap();
    let code = to.split("code=").nth(1).unwrap();
    let nonce = format!("{NONCE}={}", asked.nonce);
    assert_eq!(a.take(chat, code, Some(&nonce), 1_002).unwrap_err(), none);
    assert_ne!(a.take(chat, code, Some(&nonce), 1_002).unwrap_err(), none);

    // `frame_take` has no frame session to open, and opens none under an
    // empty id. The code is used up.
    let a = few(1);
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001), None);
    assert!(a.frame_person(Seat::Obeya, "", 1_001).is_none());
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001), None);
}

/// Checks the ids' form, that 32 of them from four `Auth`s all differ, and
/// that each of their 64 places holds more than one digit. A counter fails
/// this, one for each `Auth` or one for them all. It does not show where the
/// ids come from, or that they cannot be guessed.
#[test]
fn ids_from_auths_made_without_with_ids_differ_and_vary_at_every_place() {
    let mut ids = Vec::new();
    for _ in 0..4 {
        let a = Auth::new(sites());
        for _ in 0..8 {
            let id = a.open_session(jules(), 1_000).unwrap();
            assert_eq!(
                a.person(Some(&format!("{COOKIE}={id}")), 1_001)
                    .unwrap()
                    .login,
                "jules"
            );
            ids.push(id);
        }
    }
    for id in &ids {
        assert_eq!(id.len(), 64, "the id keeps its shape");
        let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        assert!(id.bytes().all(hex), "lowercase hex");
    }
    let different: std::collections::BTreeSet<&String> = ids.iter().collect();
    assert_eq!(different.len(), ids.len(), "no id repeats");
    for place in 0..64 {
        let digits: std::collections::BTreeSet<u8> =
            ids.iter().map(|id| id.as_bytes()[place]).collect();
        assert!(digits.len() > 1, "place {place} is the same in every id");
    }
}

// The person's token lives in this process's memory alone (I-P15b,
// #2926): these are the laws of the session that keeps it.

/// The person as the gateway's exchange answered them: account 7, and a
/// token whose kept end is `ends`.
fn signed_in(login: &str, token: &str, ends: i64) -> Person {
    Person::signed_in(login.into(), "7".into(), token.into(), ends)
}

#[test]
fn two_browsers_of_one_login_are_two_sessions_with_two_keys() {
    // The key is the session's, not the login's and not the cookie's:
    // two browsers of one login are two sessions with two tokens.
    let a = Auth::new(sites());
    let one = signed_in("jules", "gho_first", i64::MAX);
    let two = signed_in("jules", "gho_second", i64::MAX);
    assert_ne!(one.key(), two.key(), "two sessions, two keys");
    let id_one = a.open_session(one.clone(), 1_000).unwrap();
    let id_two = a.open_session(two.clone(), 1_000).unwrap();
    // One browser signs out; the other still presses with its own token.
    a.sign_out(Some(&format!("{COOKIE}={id_one}")), 1_000);
    let lent = a
        .person_by_key(two.key(), 1_001)
        .expect("the other session lends");
    assert_eq!(lent.token(), "gho_second");
    assert_eq!(lent.account(), "7");
    assert_eq!(lent.key(), two.key());
    assert_eq!(lent.ends(), i64::MAX);
    assert!(
        a.person(Some(&format!("{COOKIE}={id_two}")), 1_001)
            .is_some()
    );
    assert!(
        a.person_by_key(one.key(), 1_001).is_none(),
        "the signed-out key lends nothing"
    );
}

#[test]
fn a_key_of_no_session_lends_nothing() {
    let a = Auth::new(sites());
    a.open_session(signed_in("jules", "gho_first", i64::MAX), 1_000)
        .unwrap();
    assert!(a.person_by_key("no-such-key", 1_001).is_none());
}

#[test]
fn a_sign_in_ends_with_its_sessions_and_frames_alone() {
    // Two sessions, a frame and a frame code of one sign-in share its token; the next
    // sign-in of the login, opened after the question, has its own. One opened
    // before the question ends too.
    let a = Auth::new(sites());
    let old = signed_in("jules", "gho_first", i64::MAX);
    let new = signed_in("jules", "gho_second", i64::MAX);
    let open = |p: &Person| {
        let id = a.open_session(p.clone(), 1_000).unwrap();
        format!("{COOKIE}={id}")
    };
    let framed = |of: &str| {
        let p = a.person(Some(of), 1_000).unwrap();
        let take = |code: String| a.frame_take(Seat::Obeya, &code, VERIFIER, 1_000).unwrap();
        let code = || a.frame_code(Seat::Obeya, &p, &challenge(VERIFIER), 1_000);
        (take(code().unwrap()), code().unwrap())
    };
    let before = open(&signed_in("jules", "gho_earlier", i64::MAX));
    let (one, two) = (open(&old), open(&old));
    let gone = framed(&one);
    let asked = a.person(Some(&one), 1_000).unwrap();
    let next = open(&new);
    let kept = framed(&next);
    a.end_sign_in(&asked, 1_000);
    assert!(a.person(Some(&one), 1_001).is_none());
    assert!(a.person(Some(&two), 1_001).is_none());
    assert!(a.person(Some(&before), 1_001).is_none());
    assert!(a.person(Some(&next), 1_001).is_some());
    for ((frame, code), stays) in [(gone, false), (kept, true)] {
        assert_eq!(a.frame_alive(Seat::Obeya, &frame, 1_001), stays);
        let taken = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001);
        assert_eq!(taken.is_some(), stays);
    }
}

#[test]
fn the_kept_end_ends_every_session_of_the_sign_in() {
    // A token that ends in the middle of the day takes each session that
    // holds it, and after it nothing is lent.
    let a = Auth::new(sites());
    let p = signed_in("jules", "gho_dying", 2_000);
    let key = p.key().to_owned();
    let one = a.open_session(p.clone(), 1_000).unwrap();
    let two = a.open_session(p, 1_000).unwrap();
    assert!(a.person(Some(&format!("{COOKIE}={one}")), 1_999).is_some());
    assert!(a.person(Some(&format!("{COOKIE}={two}")), 2_000).is_none());
    assert!(
        a.person(Some(&format!("{COOKIE}={one}")), 2_000).is_none(),
        "each session of the token ends, not the one asked with"
    );
    assert!(
        a.person_by_key(&key, 2_000).is_none(),
        "nothing after the end"
    );
}

#[test]
fn neither_a_person_nor_the_auth_shows_the_token() {
    let a = Auth::new(sites());
    let p = signed_in("jules", "gho_secret", i64::MAX);
    a.open_session(p.clone(), 1_000).unwrap();
    let shown = format!("{p:?}");
    assert!(!shown.contains("gho_secret"), "{shown}");
    assert!(shown.contains("Secret"), "the token shows as a Secret");
    assert!(!format!("{a:?}").contains("gho_secret"));
}

/// Two browsers of one login hold a token each. The first one's end, met by
/// a page, a frame or the lender, takes that sign-in with its frame and
/// leaves the second. A refusal by the code host ends both, unless it comes
/// in the five minutes before the end: it is the end then. The second's own
/// refusal ends the account's sign-ins all the same.
#[test]
fn a_tokens_end_is_its_own_sign_ins_and_a_refusal_the_accounts() {
    for met_by in ["page", "frame", "lender", "refusal", "late refusal"] {
        let a = Auth::new(sites());
        let opened = |token, ends| {
            let p = signed_in("jules", token, ends);
            let id = a.open_session(p.clone(), 1_000).unwrap();
            let code = a.frame_code(Seat::Obeya, &p, &challenge(VERIFIER), 1_000);
            let frame = a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, 1_000);
            (p, format!("{COOKIE}={id}"), frame.unwrap())
        };
        let (first, one, one_frame) = opened("gho_first", 2_000);
        let (second, two, two_frame) = opened("gho_second", 9_000);
        let (_, three, _) = opened("gho_third", 9_000);
        // The five minutes are a refusal's alone: until the end it is served.
        assert!(a.person(Some(&one), 1_999).is_some(), "{met_by}");
        assert!(a.frame_person(Seat::Obeya, &one_frame, 1_999).is_some());
        assert!(a.person_by_key(first.key(), 1_999).is_some(), "{met_by}");
        match met_by {
            "page" => assert!(a.person(Some(&one), 2_000).is_none()),
            "frame" => assert!(a.frame_person(Seat::Obeya, &one_frame, 2_000).is_none()),
            "lender" => assert!(a.person_by_key(first.key(), 2_000).is_none()),
            "refusal" => a.end_sign_in(&first, 1_699),
            _ => a.end_sign_in(&first, 1_700),
        }
        // Asked at a time before the end, so that only what was ended is gone.
        assert!(a.person(Some(&one), 1_999).is_none(), "{met_by}");
        assert!(!a.frame_alive(Seat::Obeya, &one_frame, 1_999), "{met_by}");
        assert!(a.person_by_key(first.key(), 1_999).is_none(), "{met_by}");
        let stays = met_by != "refusal";
        assert_eq!(a.person(Some(&two), 2_000).is_some(), stays, "{met_by}");
        let framed = a.frame_alive(Seat::Obeya, &two_frame, 2_000);
        assert_eq!(framed, stays, "{met_by}");
        let lent = a.person_by_key(second.key(), 2_000).is_some();
        assert_eq!(lent, stays, "{met_by}");
        a.end_sign_in(&second, 2_000);
        assert!(a.person(Some(&three), 2_001).is_none(), "{met_by}");
    }
}

/// In one browser a sign-in of another account ends the frames of the one
/// before, and the same account's again leaves them open, under a new login
/// too. Where the number is not known the login says who it is.
#[test]
fn a_browser_is_one_accounts_at_a_time() {
    let who = |(login, account): (&str, &str)| {
        Person::signed_in(login.into(), account.into(), "gho_fake".into(), i64::MAX)
    };
    for (was, next, stays) in [
        (("jules", "7"), ("Jules", "8"), false),
        (("jules", "7"), ("Jules", "7"), true),
        (("jules", "7"), ("renamed", "7"), true),
        (("jules", ""), ("Jules", ""), true),
        (("jules", ""), ("teammate", ""), false),
    ] {
        let account = format!("{was:?}, {next:?}");
        let a = Auth::new(sites());
        let site = "http://industry.tehas";
        let first = who(was);
        let held = a.sign_in(site, first.clone(), None, 1_000).unwrap();
        let held = format!("{COOKIE}={held}");
        let code = a.frame_code(Seat::Obeya, &first, &challenge(VERIFIER), 1_000);
        let frame = a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, 1_000);
        let frame = frame.unwrap();
        a.sign_in(site, who(next), Some(&held), 1_001).unwrap();
        assert!(a.person(Some(&held), 1_002).is_none(), "{account}");
        let alive = a.frame_alive(Seat::Obeya, &frame, 1_002);
        assert_eq!(alive, stays, "{account}");
    }
}

/// A frame's session lasts no longer than its person's token.
#[test]
fn the_kept_end_ends_a_frame_session() {
    let a = Auth::new(sites());
    let p = signed_in("jules", "gho_dying", 2_000);
    a.session_for(p.clone(), 1_990).unwrap();
    let code = a
        .frame_code(Seat::Obeya, &p, &challenge(VERIFIER), 1_990)
        .unwrap();
    let id = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_991).unwrap();
    assert!(a.frame_alive(Seat::Obeya, &id, 1_999));
    assert!(a.frame_person(Seat::Obeya, &id, 1_999).is_some());
    assert!(!a.frame_alive(Seat::Obeya, &id, 2_000), "its stream");
    assert!(a.frame_person(Seat::Obeya, &id, 2_000).is_none(), "a call");
}

/// However often one sign-in is handed to the chat, few of the sessions
/// made so are held, and the newest is one of them.
#[test]
fn a_sign_in_holds_few_sessions_on_one_site() {
    let a = with_sites();
    let site = "http://chat.tehas";
    let landing = a.session_for(jules(), 1_000).unwrap();
    let cookie = format!("{COOKIE}={landing}");
    let mut made = Vec::new();
    for _ in 0..200 {
        let asked = a.ask(site, "/", 1_000, None).unwrap();
        let to = a.pass(state_of(&asked.url), Some(&cookie), 1_000);
        let to = to.unwrap().unwrap();
        let code = to.split("code=").nth(1).unwrap();
        let nonce = format!("{NONCE}={}", asked.nonce);
        made.push(a.take(site, code, Some(&nonce), 1_000).unwrap().0);
    }
    let lives = |id: &String| a.person(Some(&format!("{COOKIE}={id}")), 1_001).is_some();
    assert!(lives(made.last().unwrap()), "the newest");
    assert!(lives(&landing), "the landing site's own");
    let held = made.iter().filter(|id| lives(id)).count();
    assert!(held <= 8, "{held} sessions are held");
}

/// However many frames the pages of one account open, under one login or two,
/// few of their sessions are held: the one used longest ago goes. Another
/// account's stay, also where the login is the same. Where no number is known
/// each login has its own.
#[test]
fn an_account_holds_few_frame_sessions() {
    for (one, renamed, other) in [
        (("jules", "7"), ("renamed", "7"), ("jules", "8")),
        (("jules", ""), ("Jules", ""), ("teammate", "")),
    ] {
        let a = Auth::new(sites());
        let framed = |(login, account): (&str, &str), at| {
            let p = Person::signed_in(login.into(), account.into(), "gho".into(), i64::MAX);
            a.session_for(p.clone(), at).unwrap();
            let code = a.frame_code(Seat::Obeya, &p, &challenge(VERIFIER), at);
            a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, at)
                .unwrap()
        };
        let others = framed(other, 1_000);
        let used = framed(one, 1_000);
        let made: Vec<_> = (1..200)
            .map(|n| {
                assert!(a.frame_person(Seat::Obeya, &used, 1_000 + n).is_some());
                framed(if n % 2 == 0 { one } else { renamed }, 1_000 + n)
            })
            .collect();
        let lives = |id: &String| a.frame_alive(Seat::Obeya, id, 1_200);
        assert!(lives(&others), "{other:?}");
        assert!(lives(&used) && lives(made.last().unwrap()), "{one:?}");
        let held = made.iter().filter(|id| lives(id)).count();
        assert!(held <= 32, "{one:?}: {held} frame sessions are held");
    }
}

/// Hands out ids, and signs the person out in the middle of the call that
/// asks for the id numbered `at`.
#[derive(Default)]
struct EndsAt {
    next: std::sync::atomic::AtomicU32,
    at: std::sync::atomic::AtomicU32,
    auth: std::sync::OnceLock<std::sync::Weak<Auth>>,
}

struct Shared(std::sync::Arc<EndsAt>);

impl IdSource for Shared {
    fn next_id(&self) -> Result<String, NoId> {
        use std::sync::atomic::Ordering::SeqCst;
        let n = self.0.next.fetch_add(1, SeqCst) + 1;
        if n == self.0.at.load(SeqCst) {
            self.0.auth.get().unwrap().upgrade().unwrap().sign_out(
                // The landing session's is the first id.
                Some(&format!("{COOKIE}={:064x}", 1)),
                1_000,
            );
        }
        Ok(format!("{n:064x}"))
    }
}

/// A sign-out in the middle of a hand-off, whichever of its steps it
/// meets, leaves no session of the chat's and none of a frame's.
#[test]
fn a_sign_out_covers_what_opens_beside_it() {
    use std::sync::atomic::Ordering::SeqCst;
    let chat = "http://chat.tehas";
    // The landing session is id 1 and what the chat asks takes two; the
    // pass, the take, and the frame's take draw one each.
    for at in [4, 5, 7] {
        let ids = std::sync::Arc::new(EndsAt::default());
        let a = std::sync::Arc::new(with_sites().with_ids(Shared(std::sync::Arc::clone(&ids))));
        ids.auth.set(std::sync::Arc::downgrade(&a)).unwrap();
        ids.at.store(at, SeqCst);
        let p = jules();
        let landing = a.session_for(p.clone(), 1_000).unwrap();
        let landing = format!("{COOKIE}={landing}");
        let asked = a.ask(chat, "/", 1_000, None).unwrap();
        let to = a.pass(state_of(&asked.url), Some(&landing), 1_000).unwrap();
        let to = to.unwrap();
        let nonce = format!("{NONCE}={}", asked.nonce);
        let code = to.split("code=").nth(1).unwrap();
        let took = a.take(chat, code, Some(&nonce), 1_000);
        if at < 6 {
            assert!(took.is_err(), "id {at}");
            continue;
        }
        let (chat_id, _) = took.unwrap();
        let code = a.frame_code(Seat::Obeya, &p, &challenge(VERIFIER), 1_000);
        let frame = a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, 1_000);
        assert_eq!(frame, None, "id {at}");
        let chat_cookie = format!("{COOKIE}={chat_id}");
        assert!(a.person(Some(&chat_cookie), 1_000).is_none());
    }
}

/// Whose frames a sign-out ends: those of its account, by the number, and
/// those of its login where no number is known. Two people without a number
/// are two.
#[test]
fn a_sign_out_ends_the_frames_of_its_account() {
    let who = |login: &str, account: &str| {
        Person::signed_in(login.into(), account.into(), "gho_fake".into(), i64::MAX)
    };
    for (out, other, stays) in [
        (("jules", "7"), ("renamed", "7"), false),
        (("jules", "7"), ("jules", "8"), true),
        (("jules", ""), ("Jules", ""), false),
        (("jules", ""), ("teammate", ""), true),
    ] {
        let a = Auth::new(sites());
        let first = a.open_session(who(out.0, out.1), 1_000).unwrap();
        let two = who(other.0, other.1);
        a.open_session(two.clone(), 1_000).unwrap();
        let code = a.frame_code(Seat::Obeya, &two, &challenge(VERIFIER), 1_000);
        let frame = a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, 1_000);
        a.sign_out(Some(&format!("{COOKIE}={first}")), 1_000);
        let alive = a.frame_alive(Seat::Obeya, &frame.unwrap(), 1_001);
        assert_eq!(alive, stays, "{out:?}, {other:?}");
    }
}

/// Whose sign-ins the refusal of a token ends: those of its account, by the
/// number, whatever the login; those of the login where no number is known;
/// and none where the sign-in it was asked for is over already.
#[test]
fn a_refusal_ends_the_sign_ins_of_its_account() {
    let who = |login: &str, account: &str| {
        Person::signed_in(login.into(), account.into(), "gho_fake".into(), i64::MAX)
    };
    for (refused, other, stays) in [
        (("jules", "7"), ("jules", "8"), true),
        (("jules", "7"), ("renamed", "7"), false),
        (("jules", ""), ("Jules", ""), false),
        (("jules", ""), ("teammate", ""), true),
    ] {
        for over in [false, true] {
            let a = Auth::new(sites());
            let (one, two) = (who(refused.0, refused.1), who(other.0, other.1));
            let first = a.open_session(one.clone(), 1_000).unwrap();
            let second = a.open_session(two.clone(), 1_000).unwrap();
            let code = a.frame_code(Seat::Obeya, &two, &challenge(VERIFIER), 1_000);
            let frame = a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, 1_000);
            if over {
                a.sign_out(Some(&format!("{COOKIE}={first}")), 1_000);
            }
            // A sign-out ends the frames of the same person.
            let framed = a.frame_alive(Seat::Obeya, frame.as_ref().unwrap(), 1_001);
            a.end_sign_in(&one, 1_001);
            let case = format!("{refused:?}, {other:?}, over: {over}");
            let live = |id: &str| a.person(Some(&format!("{COOKIE}={id}")), 1_002).is_some();
            assert!(!live(&first), "{case}");
            assert_eq!(live(&second), stays || over, "{case}");
            let alive = a.frame_alive(Seat::Obeya, frame.as_ref().unwrap(), 1_002);
            assert_eq!(alive, framed && (stays || over), "{case}");
        }
    }
}

/// A refusal ends the account's sign-ins up to the question it answers, each
/// with its session on the chat, its frame, its frame code and its hand-off
/// under way. One that opened since stays with all of them, in the same second
/// too, and ends by the refusal of its own token. A question of which nobody
/// says when it began ends them all.
#[test]
fn a_refusal_ends_the_sign_ins_there_were_when_it_was_asked() {
    const CHAT: &str = "http://chat.tehas";
    let verified = challenge(VERIFIER);
    for asked_at in ["its look up", "the lender's", "its frame's", "no time"] {
        let a = with_sites();
        let handed = |landing: &str| {
            let asked = a.ask(CHAT, "/", 1_000, None).unwrap();
            let to = a.pass(state_of(&asked.url), Some(landing), 1_000);
            let to = to.unwrap().unwrap();
            let code = to.split("code=").nth(1).unwrap().to_owned();
            (code, format!("{NONCE}={}", asked.nonce))
        };
        let take = |(code, nonce): &(String, String)| a.take(CHAT, code, Some(nonce), 1_000);
        let opens = |login: &str, account: &str| {
            let who = Person::signed_in(login.into(), account.into(), "gho_fake".into(), i64::MAX);
            let id = a.open_session(who, 1_000).unwrap();
            let landing = format!("{COOKIE}={id}");
            let who = a.person(Some(&landing), 1_000).unwrap();
            let chat = format!("{COOKIE}={}", take(&handed(&landing)).unwrap().0);
            let code = || a.frame_code(Seat::Obeya, &who, &verified, 1_000).unwrap();
            let frame = a.frame_take(Seat::Obeya, &code(), VERIFIER, 1_000).unwrap();
            (landing.clone(), chat, frame, code(), handed(&landing))
        };
        let lives = |s: &(String, String, String, String, (String, String))| {
            let framed = a.frame_take(Seat::Obeya, &s.3, VERIFIER, 1_000);
            [
                a.person(Some(&s.0), 1_000).is_some(),
                a.person(Some(&s.1), 1_000).is_some(),
                a.frame_alive(Seat::Obeya, &s.2, 1_000),
                framed.is_some(),
                take(&s.4).is_ok(),
            ]
        };
        let (asks, older) = (opens("jules", "7"), opens("jules", "7"));
        let other = opens("ada", "8");
        let person = a.person(Some(&asks.0), 1_000).unwrap();
        let asked = match asked_at {
            "its look up" => person.looked_up(),
            "the lender's" => a.person_by_key(person.key(), 1_000).unwrap(),
            "its frame's" => a.frame_person(Seat::Obeya, &asks.2, 1_000).unwrap(),
            _ => Person::signed_in("jules".into(), "7".into(), "gho_fake".into(), i64::MAX),
        };
        let newer = opens("renamed", "7");
        // A refused token ends its own sign-in, looked up before it opened too.
        let early = Person::new("early".into(), "gho_fake".into()).looked_up();
        let id = a.open_session(early.clone(), 1_000).unwrap();
        a.end_sign_in(&early, 1_000);
        assert!(a.person(Some(&format!("{COOKIE}={id}")), 1_000).is_none());
        if asked_at == "no time" {
            let id = a.open_session(asked.clone(), 1_000).unwrap();
            a.end_sign_in(&asked, 1_000);
            assert!(a.person(Some(&format!("{COOKIE}={id}")), 1_000).is_none());
            assert_eq!(lives(&newer), [false; 5], "{asked_at}");
            continue;
        }
        a.end_sign_in(&asked, 1_000);
        for ended in [&older, &asks] {
            assert_eq!(lives(ended), [false; 5], "{asked_at}");
        }
        assert_eq!(lives(&newer), [true; 5], "{asked_at}");
        let next = a.person(Some(&newer.0), 1_000).unwrap();
        a.end_sign_in(&next, 1_000);
        assert!(a.person(Some(&newer.0), 1_000).is_none(), "{asked_at}");
        assert!(!a.frame_alive(Seat::Obeya, &newer.2, 1_000), "{asked_at}");
        assert_eq!(lives(&other), [true; 5], "{asked_at}");
    }
}

/// A browser that `login` of `account` signs in with at 1_000: its cookie.
fn browser(a: &Auth, login: &str, account: &str) -> String {
    let who = Person::signed_in(login.into(), account.into(), "gho_fake".into(), i64::MAX);
    format!("{COOKIE}={}", a.open_session(who, 1_000).unwrap())
}

/// The person of `cookie`, as who asks the code host with their token has
/// them.
fn asks(a: &Auth, cookie: &str) -> Person {
    a.person(Some(cookie), 1_000).unwrap()
}

fn lives(a: &Auth, cookie: &str) -> bool {
    a.person(Some(cookie), 1_000).is_some()
}

/// Two questions under way with a sign-in that opened between them, both
/// refused: whichever answer comes first, those that were there when the
/// later question began end, and one that opened since stays. The later one
/// is the same sign-in's or an older one's.
#[test]
fn two_refusals_end_the_same_sign_ins_in_either_order() {
    for later_first in [true, false] {
        for of_the_same in [true, false] {
            let a = Auth::new(sites());
            let (older, own) = (browser(&a, "jules", "7"), browser(&a, "jules", "7"));
            let other = browser(&a, "ada", "8");
            let first = asks(&a, &own);
            let between = browser(&a, "renamed", "7");
            let second = asks(&a, if of_the_same { &own } else { &older });
            let newer = browser(&a, "jules", "7");
            let answers = match later_first {
                true => [&second, &first],
                false => [&first, &second],
            };
            for refused in answers {
                a.end_sign_in(refused, 1_000);
            }
            let case = format!("later first: {later_first}, of the same: {of_the_same}");
            for ended in [&older, &own, &between] {
                assert!(!lives(&a, ended), "{case}");
            }
            assert!(lives(&a, &newer) && lives(&a, &other), "{case}");
        }
    }
}

/// How a sign-in may end while the code host is asked with its token.
const GOES: [&str; 5] = [
    "signs out",
    "another took its browser",
    "its frame signs out",
    "its frame goes with another's sign-out",
    "signs out of another site",
];

/// A question under way whose sign-in then ends as `goes` says: the auth, who
/// asked, and the browsers of the account that were there before it and that
/// opened after it.
fn gone(goes: &str) -> (Auth, Person, Vec<String>, String) {
    let a = with_sites();
    let own = browser(&a, "jules", "7");
    let older = browser(&a, "jules", "7");
    let mut asker = asks(&a, &own);
    let framed = || {
        let code = a.frame_code(Seat::Obeya, &asker, &challenge(VERIFIER), 1_000);
        let frame = a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, 1_000);
        frame.unwrap()
    };
    let mut left = vec![older.clone()];
    match goes {
        "signs out" => a.sign_out(Some(&own), 1_000),
        "another took its browser" => {
            let who = Person::signed_in("ada".into(), "8".into(), "gho_fake".into(), i64::MAX);
            a.sign_in("http://industry.tehas", who, Some(&own), 1_000)
                .unwrap();
        }
        "signs out of another site" => {
            let asked = a.ask("http://chat.tehas", "/", 1_000, None).unwrap();
            let to = a.pass(state_of(&asked.url), Some(&own), 1_000);
            let to = to.unwrap().unwrap();
            let code = to.split("code=").nth(1).unwrap();
            let nonce = format!("{NONCE}={}", asked.nonce);
            let took = a.take("http://chat.tehas", code, Some(&nonce), 1_000);
            let chat = format!("{COOKIE}={}", took.unwrap().0);
            a.sign_out_at("http://chat.tehas", Some(&chat), 1_000);
        }
        // Its session was idle too long; the frame was in use.
        framed_alone => {
            let frame = framed();
            let near = 1_000 + IDLE;
            assert!(a.frame_person(Seat::Obeya, &frame, near).is_some());
            assert!(a.person(Some(&older), near).is_some());
            assert!(a.person(Some(&own), near + 1).is_none());
            asker = a.frame_person(Seat::Obeya, &frame, near + 1).unwrap();
            if framed_alone == "its frame signs out" {
                assert!(a.frame_end(Seat::Obeya, &frame, near + 1));
            } else {
                let third = browser(&a, "jules", "7");
                a.sign_out(Some(&third), near + 1);
                left.push(third);
            }
        }
    }
    let newer = browser(&a, "jules", "7");
    (a, asker, left, newer)
}

/// The refusal of a token ends the account's other sign-ins also where the
/// one it was asked for has ended meanwhile: those there were when it was
/// asked, and none that opened since.
#[test]
fn a_refusal_counts_where_its_sign_in_ended_meanwhile() {
    for goes in GOES {
        let (a, asker, older, newer) = gone(goes);
        // None but the one that was asked for has ended yet.
        assert!(lives(&a, &older[0]), "{goes}");
        a.end_sign_in(&asker, 1_010);
        for o in &older {
            assert!(!lives(&a, o), "{goes}");
        }
        assert!(lives(&a, &newer), "{goes}");
    }
}

/// A sign-out alone ends no other browser's sign-in: not by itself, nor by a
/// question that began before it and was lent no token after it. The code
/// host refused nothing there.
#[test]
fn a_question_that_was_lent_no_token_ends_no_other_sign_in() {
    let a = Auth::new(sites());
    let (older, own) = (browser(&a, "jules", "7"), browser(&a, "jules", "7"));
    let (first, second) = (asks(&a, &own), asks(&a, &own));
    assert!(a.person_by_key(first.key(), 1_000).is_some());
    a.sign_out(Some(&own), 1_000);
    assert!(lives(&a, &older));
    assert!(a.person_by_key(second.key(), 1_000).is_none());
    a.end_sign_in(&second, 1_000);
    assert!(lives(&a, &older), "nothing was refused");
    // One that began after the end is lent nothing either.
    let late = second.looked_up();
    a.end_sign_in(&late, 1_000);
    assert!(lives(&a, &older), "it began after the end");
    a.end_sign_in(&first, 1_000);
    assert!(!lives(&a, &older), "this one's token was refused");
}

/// A token that ran out, or is about to, ends its own sign-in alone, also
/// where that one has signed out before the code host answers.
#[test]
fn a_token_that_ran_out_after_a_sign_out_ends_no_other() {
    for (signs_out, answered) in [(true, 1_800), (true, 2_100), (false, 1_800), (false, 2_100)] {
        let a = Auth::new(sites());
        let older = browser(&a, "jules", "7");
        let short = a
            .open_session(signed_in("jules", "gho_fake", 2_000), 1_000)
            .unwrap();
        let own = format!("{COOKIE}={short}");
        let asker = asks(&a, &own);
        if signs_out {
            a.sign_out(Some(&own), 1_500);
        }
        for _ in 0..2 {
            a.end_sign_in(&asker, answered);
        }
        assert!(!lives(&a, &own), "{signs_out}, {answered}");
        assert!(lives(&a, &older), "{signs_out}, {answered}");
    }
}

/// What is kept of the sign-ins that ended is dropped after ten minutes, and
/// the oldest first past the most that are kept.
#[test]
fn an_end_is_kept_for_a_short_while_and_few_are() {
    for (answered, counts) in [(1_600, true), (1_601, false)] {
        let a = Auth::new(sites());
        let (older, own) = (browser(&a, "jules", "7"), browser(&a, "jules", "7"));
        let asker = asks(&a, &own);
        a.sign_out(Some(&own), 1_000);
        a.end_sign_in(&asker, answered);
        assert_eq!(lives(&a, &older), !counts, "{answered}");
    }
    for (more, counts) in [(1_023, true), (1_024, false)] {
        let a = Auth::new(sites());
        let (older, own) = (browser(&a, "jules", "7"), browser(&a, "jules", "7"));
        let asker = asks(&a, &own);
        a.sign_out(Some(&own), 1_000);
        for _ in 0..more {
            let other = browser(&a, "ada", "8");
            a.sign_out(Some(&other), 1_000);
        }
        a.end_sign_in(&asker, 1_000);
        assert_eq!(lives(&a, &older), !counts, "{more} more");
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

/// Shares go by the number of the account, whatever its login is, and by the login
/// where there is no number, in whatever case. A login of digits is no number.
#[test]
fn a_person_is_counted_by_the_account() {
    let counted = |login: &str, account: &str| {
        Person::signed_in(login.into(), account.into(), "made-up".into(), i64::MAX).counted_as()
    };
    assert_eq!(counted("person-1", "7"), counted("person-2", "7"));
    assert_ne!(counted("person-1", "7"), counted("person-1", "8"));
    assert_eq!(counted("person-1", ""), counted("Person-1", ""));
    assert_ne!(counted("person-1", ""), counted("person-2", ""));
    assert_ne!(counted("7", ""), counted("person-1", "7"));
}
