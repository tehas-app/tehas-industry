//! Signing and the laptop's check. `now` is a parameter everywhere; no
//! test reads a clock.

use fleet::Seconds;
use fleet::keys::Key;
use fleet::ticket::{Refused, TICKET_LIFE, Ticket, sign, verify};

const SHOWN: Seconds = 1_800_000_000;
const PLAN: &[u8] = br#"{"format":1,"industry":"tehas","settings":"","release":{"from":"","to":""},"factories":[]}"#;

fn key(fill: u8) -> Key {
    Key::from_bytes(&[fill; 32]).unwrap()
}

#[test]
fn a_ticket_holds_for_its_plan_until_it_expires() {
    let k = key(1);
    let t = sign(&k, PLAN, SHOWN);
    assert_eq!(t.expires, SHOWN + TICKET_LIFE);
    assert_eq!(verify(&k, PLAN, &t, t.expires, SHOWN), Ok(()));
    assert_eq!(
        verify(&k, PLAN, &t, t.expires, SHOWN + TICKET_LIFE - 1),
        Ok(())
    );
    assert_eq!(
        verify(&k, PLAN, &t, t.expires, SHOWN + TICKET_LIFE),
        Err(Refused::Expired)
    );
}

#[test]
fn changed_plan_bytes_are_refused() {
    let k = key(1);
    let t = sign(&k, PLAN, SHOWN);
    let mut other = PLAN.to_vec();
    let at = other.len() - 3;
    other[at] = b'X';
    assert_eq!(verify(&k, &other, &t, t.expires, SHOWN), Err(Refused::Tag));
    assert_eq!(verify(&k, b"", &t, t.expires, SHOWN), Err(Refused::Tag));
}

#[test]
fn another_key_is_refused() {
    let t = sign(&key(1), PLAN, SHOWN);
    assert_eq!(
        verify(&key(2), PLAN, &t, t.expires, SHOWN),
        Err(Refused::Tag)
    );
}

#[test]
fn a_rewritten_expiry_with_the_tag_untouched_is_refused() {
    let k = key(1);
    let t = sign(&k, PLAN, SHOWN);
    let deadline = t.expires;
    for expires in [
        deadline + 1,
        deadline + 3600,
        deadline + 10 * TICKET_LIFE,
        deadline - 1,
    ] {
        let rewritten = Ticket {
            expires,
            tag: t.tag.clone(),
        };
        assert_eq!(
            verify(&k, PLAN, &rewritten, deadline, SHOWN + 60),
            Err(Refused::Expiry),
            "expires {expires}"
        );
    }
    // Even a check wrongly handed the rewritten field as its deadline does
    // not hold a ticket for more than one life from its own `now`.
    let far = Ticket {
        expires: deadline + 10 * TICKET_LIFE,
        tag: t.tag.clone(),
    };
    assert_eq!(
        verify(&k, PLAN, &far, far.expires, SHOWN),
        Err(Refused::ClockBehind)
    );
    // The same rewrite, carried as the rendered string.
    let s = t.render();
    let (_, tag) = s.split_once('-').unwrap();
    let carried = Ticket::parse(&format!("{}-{tag}", deadline + 3600)).unwrap();
    assert_eq!(carried.tag, t.tag);
    assert_eq!(
        verify(&k, PLAN, &carried, deadline, SHOWN),
        Err(Refused::Expiry)
    );
}

#[test]
fn a_clock_behind_the_laptops_buys_no_time() {
    let k = key(1);
    let t = sign(&k, PLAN, SHOWN);
    // A clock an hour behind the one that signed sees the deadline more
    // than a ticket's life away, and refuses rather than holding longer.
    assert_eq!(
        verify(&k, PLAN, &t, t.expires, SHOWN - 3600),
        Err(Refused::ClockBehind)
    );
    // Past the laptop's deadline nothing holds, whatever the clock.
    assert_eq!(
        verify(&k, PLAN, &t, t.expires, t.expires),
        Err(Refused::Expired)
    );
}

#[test]
fn the_ticket_life_is_its_own_and_not_the_browser_tokens() {
    // A browser sign-in token lived four hours.
    const BROWSER_TOKEN_LIFE: i64 = 4 * 3600;
    assert_eq!(TICKET_LIFE, 6 * 3600);
    assert_ne!(TICKET_LIFE, BROWSER_TOKEN_LIFE);
}

#[test]
fn a_ticket_renders_and_parses_and_its_debug_leaves_the_tag_out() {
    let t = sign(&key(1), PLAN, SHOWN);
    let s = t.render();
    assert!(s.starts_with(&format!("{}-", SHOWN + TICKET_LIFE)), "{s}");
    assert_eq!(Ticket::parse(&s), Some(t.clone()));
    assert_eq!(Ticket::parse("nope"), None);
    assert_eq!(Ticket::parse("12-zz"), None);
    let debug = format!("{t:?}");
    assert!(!debug.contains(s.split_once('-').unwrap().1), "{debug}");
}

#[test]
fn a_key_must_be_32_bytes() {
    assert!(Key::from_bytes(&[0; 31]).is_none());
    assert!(Key::from_bytes(&[0; 33]).is_none());
    assert_eq!(format!("{:?}", key(7)), "Key(..)");
}
