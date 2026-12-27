use std::sync::Barrier;

use workshop_auth::challenge;

use super::*;
use crate::people::{ACCOUNT_MAX, AGE_MAX, HANDLES_MAX};

const START: i64 = 1_800_000_000;
const FAR: i64 = 4_000_000_000;
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const HERE: &str = "crane";
const THERE: &str = "hoist";

fn person(account: &str, ends: i64) -> Person {
    let login = format!("person-{account}");
    Person::signed_in(login, account.to_owned(), "hush-token".to_owned(), ends)
}

fn start() -> Moment {
    Moment {
        wall: START,
        steady: Instant::now(),
    }
}

fn at(start: Moment, seconds: u64) -> Moment {
    Moment {
        wall: start.wall + seconds as i64,
        steady: start.steady + Duration::from_secs(seconds),
    }
}

fn open(people: &People, account: &str, now: Moment) -> String {
    let handle = people.open(person(account, FAR), now).unwrap();
    handle.expose().to_owned()
}

fn code(people: &People, handle: &str, annex: &str, now: Moment) -> String {
    let code = people.frame_code(handle, annex, &challenge(VERIFIER), now);
    code.unwrap().expose().to_owned()
}

fn take(people: &People, annex: &str, code: &str, now: Moment) -> Option<String> {
    let id = people.frame_take(annex, code, VERIFIER, now)?;
    Some(id.expose().to_owned())
}

fn frame(people: &People, handle: &str, annex: &str, now: Moment) -> String {
    take(people, annex, &code(people, handle, annex, now), now).unwrap()
}

#[test]
fn a_code_is_traded_once_for_a_session_of_its_person() {
    let (people, now) = (People::default(), start());
    let handle = open(&people, "1", now);
    let code = code(&people, &handle, HERE, now);
    let id = take(&people, HERE, &code, now).unwrap();
    for word in [&code, &id] {
        let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        assert!(word.len() == 64 && word.bytes().all(hex));
    }
    assert!(code != id && code != handle && id != handle);
    assert_eq!(take(&people, HERE, &code, now), None, "once");
    let of_frame = people.frame_person(HERE, &id, now).unwrap();
    let of_handle = people.person(&handle, now).unwrap();
    assert_eq!(of_frame.login, "person-1");
    assert_eq!(of_frame.key(), of_handle.key(), "one sign-in, one token");
    // Neither word stands for another.
    assert!(people.person(&id, now).is_none() && people.person(&code, now).is_none());
    assert!(people.frame_person(HERE, &handle, now).is_none());
    assert!(!people.frame_alive(HERE, &code, now));
}

#[test]
fn a_code_is_good_for_a_minute() {
    for (seconds, good) in [(59, true), (60, false)] {
        let (people, start) = (People::default(), start());
        let handle = open(&people, "1", start);
        let code = code(&people, &handle, HERE, start);
        let took = take(&people, HERE, &code, at(start, seconds));
        assert_eq!(took.is_some(), good, "{seconds}");
    }
}

#[test]
fn a_wrong_verifier_uses_the_code_up() {
    let other = "a".repeat(43);
    for wrong in [other.as_str(), "", &VERIFIER[..42], &challenge(VERIFIER)] {
        let (people, now) = (People::default(), start());
        let handle = open(&people, "1", now);
        let code = code(&people, &handle, HERE, now);
        assert!(people.frame_take(HERE, &code, wrong, now).is_none());
        assert_eq!(take(&people, HERE, &code, now), None, "{wrong}");
    }
}

/// Another annex neither trades nor spends a code, and a session is nothing
/// to it.
#[test]
fn a_code_and_a_session_are_of_one_annex() {
    let (people, now) = (People::default(), start());
    let handle = open(&people, "1", now);
    let code = code(&people, &handle, HERE, now);
    // Another's name may begin as this one's does.
    let longer = format!("{HERE}-two");
    let others = [THERE, &longer, &HERE[..3], ""];
    for other in others {
        assert_eq!(take(&people, other, &code, now), None, "{other}");
    }
    let id = take(&people, HERE, &code, now).expect("the code is still good");
    for other in others {
        assert!(people.frame_person(other, &id, now).is_none(), "{other}");
        assert!(!people.frame_alive(other, &id, now) && !people.frame_end(other, &id));
    }
    assert!(people.frame_alive(HERE, &id, now));
    assert!(people.frame_end(HERE, &id) && !people.frame_end(HERE, &id));
    assert!(!people.frame_alive(HERE, &id, now));
    assert!(people.person(&handle, now).is_some(), "the sign-in stays");
}

#[test]
fn no_code_without_a_live_handle() {
    let (people, now) = (People::default(), start());
    let handle = open(&people, "1", now);
    let upper = handle.to_uppercase();
    for odd in ["", "person-1", &handle[..63], &upper] {
        let refused = people.frame_code(odd, HERE, &challenge(VERIFIER), now);
        assert_eq!(refused.unwrap_err(), NoCode::SignedOut, "{odd}");
    }
    people.end(&handle);
    let refused = people.frame_code(&handle, HERE, &challenge(VERIFIER), now);
    assert_eq!(refused.unwrap_err(), NoCode::SignedOut);
    assert_eq!(people.counts(), (0, 0, 0));
}

/// A sign-in that ends takes its codes and its sessions along, whichever way
/// it ends. Another person's stay.
#[test]
fn no_frame_outlives_its_sign_in() {
    type End = fn(&People, &str, Moment) -> Moment;
    let ends: [(&str, End); 6] = [
        ("given back", |people, handle, now| {
            people.end(handle);
            now
        }),
        ("its token refused", |people, handle, now| {
            let asked = people.person(handle, now).unwrap();
            assert!(people.end_refused(&asked, now));
            now
        }),
        ("another token of the person refused", |people, _, now| {
            let later = open(people, "1", now);
            let asked = people.person(&later, now).unwrap();
            assert!(people.end_refused(&asked, now));
            now
        }),
        ("pushed out by the person's later ones", |people, _, now| {
            for n in 1..=ACCOUNT_MAX as u64 {
                open(people, "1", at(now, n));
            }
            now
        }),
        ("the provider's end", |_, _, now| at(now, 3600)),
        ("the provider's end, swept", |people, _, now| {
            let then = at(now, 3600);
            people.sweep(then);
            then
        }),
    ];
    for (how, end) in ends {
        let (people, start) = (People::default(), start());
        let mine = people.open(person("1", START + 3600), start).unwrap();
        let mine = mine.expose();
        let other = open(&people, "2", start);
        let mines = [HERE, THERE].map(|annex| (annex, frame(&people, mine, annex, start)));
        let others = frame(&people, &other, HERE, start);
        // Codes that are not traded yet, made as late as may be.
        let late = if how.starts_with("the provider") {
            3599
        } else {
            0
        };
        let my_code = code(&people, mine, HERE, at(start, late));
        let others_code = code(&people, &other, HERE, at(start, late));

        let now = end(&people, mine, start);
        for (annex, id) in &mines {
            assert!(!people.frame_alive(annex, id, now), "{how}");
            assert!(people.frame_person(annex, id, now).is_none(), "{how}");
        }
        assert_eq!(take(&people, HERE, &my_code, now), None, "{how}");
        assert!(people.frame_alive(HERE, &others, now), "{how}");
        assert!(take(&people, HERE, &others_code, now).is_some(), "{how}");
        // And nothing of it is held any more.
        people.sweep(now);
        assert_eq!(people.counts().1, 0, "{how}");
        assert_eq!(people.counts().2, 2, "{how}");
    }
}

/// A refused token ends the frames of every sign-in of its person.
#[test]
fn a_refused_token_ends_the_person_s_frames_of_every_handle() {
    let (people, now) = (People::default(), start());
    let handles = ["1", "1", "1", "2"].map(|account| open(&people, account, now));
    let ids = handles.each_ref().map(|h| frame(&people, h, HERE, now));
    // The frame's own person is what the refusal is of.
    let asked = people.frame_person(HERE, &ids[1], now).unwrap();
    assert!(people.end_refused(&asked, now));
    let lives = ids.map(|id| people.frame_alive(HERE, &id, now));
    assert_eq!(lives, [false, false, false, true]);
    assert_eq!(people.counts(), (1, 0, 1));
}

#[test]
fn a_restart_leaves_no_code_and_no_session() {
    let (people, now) = (People::default(), start());
    let handle = open(&people, "1", now);
    let id = frame(&people, &handle, HERE, now);
    let code = code(&people, &handle, HERE, now);
    let after = People::default();
    assert!(!after.frame_alive(HERE, &id, now));
    assert_eq!(take(&after, HERE, &code, now), None);
}

/// Without a word of the program: twelve hours without a call, and a day after
/// the sign-in however often it is called.
#[test]
fn a_session_ends_by_itself() {
    let hour = 3600;
    let (idle, age) = (FRAME_IDLE.as_secs(), FRAME_AGE_MAX.as_secs());
    for (what, calls, last) in [
        ("no call", vec![], idle - 1),
        ("a call after an hour", vec![hour], hour + idle - 1),
        (
            "a call each hour",
            (1..24).map(|n| n * hour).collect(),
            age - 1,
        ),
    ] {
        for (seconds, lives) in [(last, true), (last + 1, false)] {
            let (people, start) = (People::default(), start());
            let handle = open(&people, "1", start);
            let id = frame(&people, &handle, HERE, start);
            for call in &calls {
                let now = at(start, *call);
                assert!(people.frame_person(HERE, &id, now).is_some(), "{what}");
                // A stream that looks is no call.
                assert!(people.frame_alive(HERE, &id, at(start, call + 1)));
            }
            let then = at(start, seconds);
            assert_eq!(people.frame_alive(HERE, &id, then), lives, "{what}");
            people.sweep(then);
            assert_eq!(people.counts().2, usize::from(lives), "{what}, swept");
            let named = people.frame_person(HERE, &id, then).is_some();
            assert_eq!(named, lives, "{what}, named");
        }
    }
    // Past the day there is no new one either, though the handle has a little
    // time left.
    assert!(AGE_MAX > FRAME_AGE_MAX);
    let (people, start) = (People::default(), start());
    let handle = open(&people, "1", start);
    people.person(&handle, start).unwrap();
    let early = code(&people, &handle, HERE, at(start, age - 1));
    let then = at(start, age);
    assert_eq!(take(&people, HERE, &early, then), None);
    let refused = people.frame_code(&handle, HERE, &challenge(VERIFIER), then);
    assert_eq!(refused.unwrap_err(), NoCode::SignedOut);
}

/// The wall's clock set back makes nothing younger.
#[test]
fn the_times_go_by_the_clock_that_nobody_sets() {
    let (people, start) = (People::default(), start());
    let handle = open(&people, "1", start);
    let id = frame(&people, &handle, HERE, start);
    let code = code(&people, &handle, HERE, start);
    let mut then = at(start, 60);
    then.wall = START - 3600;
    assert_eq!(take(&people, HERE, &code, then), None);
    then.steady = start.steady + FRAME_IDLE;
    assert!(!people.frame_alive(HERE, &id, then));
}

/// Each sign-in has its own room, so nobody's flood reaches another's.
#[test]
fn a_flood_drops_the_oldest_of_its_own_sign_in() {
    let (people, start) = (People::default(), start());
    let (mine, other) = (open(&people, "1", start), open(&people, "2", start));
    let oldest = code(&people, &other, HERE, start);
    let codes: Vec<String> = (0..=CODES_MAX as u64)
        .map(|n| code(&people, &mine, HERE, at(start, 1 + n)))
        .collect();
    let now = at(start, 30);
    assert_eq!(people.counts().1, CODES_MAX + 1);
    assert_eq!(take(&people, HERE, &codes[0], now), None);
    assert!(take(&people, HERE, &codes[1], now).is_some());
    assert!(take(&people, HERE, &oldest, now).is_some());

    let (people, now) = (People::default(), start);
    let (mine, other) = (open(&people, "1", now), open(&people, "2", now));
    let oldest = frame(&people, &other, HERE, now);
    let ids: Vec<String> = (0..FRAMES_MAX as u64)
        .map(|n| frame(&people, &mine, HERE, at(now, 1 + n)))
        .collect();
    // The first is called again, so the second is the longest without a call.
    let now = at(start, 1000);
    assert!(people.frame_person(HERE, &ids[0], now).is_some());
    frame(&people, &mine, HERE, now);
    assert_eq!(people.counts().2, FRAMES_MAX + 1);
    let alive = |id: &str| people.frame_alive(HERE, id, now);
    assert!(alive(&ids[0]) && !alive(&ids[1]) && alive(&ids[2]) && alive(&oldest));
}

#[test]
fn nothing_of_a_frame_is_printed() {
    let (people, now) = (People::default(), start());
    let handle = open(&people, "1", now);
    let code = people.frame_code(&handle, HERE, &challenge(VERIFIER), now);
    let code = code.unwrap();
    let id = people
        .frame_take(HERE, code.expose(), VERIFIER, now)
        .unwrap();
    let printed = format!("{people:?} {code:?} {id:?} {:?}", NoCode::SignedOut);
    for hidden in [handle.as_str(), code.expose(), id.expose(), "hush", HERE] {
        assert!(!printed.contains(hidden), "{printed}");
    }
}

/// An end beside a making and a trade leaves nothing alive, whichever comes
/// first.
#[test]
fn no_making_and_no_trade_beside_an_end_leaves_a_frame() {
    type End = fn(&People, &str, &str, Moment);
    let ends: [End; 2] = [
        |people, handle, _, _| people.end(handle),
        |people, _, key, now| {
            if let Some(asked) = people.person_by_key(key, now) {
                people.end_refused(&asked, now);
            }
        },
    ];
    for end in ends {
        for _ in 0..1000 {
            let (people, now) = (People::default(), start());
            let handle = open(&people, "1", now);
            let key = people.person(&handle, now).unwrap().key().to_owned();
            let early = code(&people, &handle, HERE, now);
            let together = Barrier::new(3);
            let (made, traded) = std::thread::scope(|s| {
                let made = s.spawn(|| {
                    together.wait();
                    people.frame_code(&handle, HERE, &challenge(VERIFIER), now)
                });
                let traded = s.spawn(|| {
                    together.wait();
                    take(&people, HERE, &early, now)
                });
                together.wait();
                end(&people, &handle, &key, now);
                (made.join().unwrap(), traded.join().unwrap())
            });
            assert_eq!(people.counts(), (0, 0, 0));
            if let Ok(code) = made {
                assert_eq!(take(&people, HERE, code.expose(), now), None);
            }
            assert!(traded.is_none_or(|id| !people.frame_alive(HERE, &id, now)));
        }
    }
}

/// Of trades of one code at the same moment one alone gets a session.
#[test]
fn one_of_the_trades_of_a_code_wins() {
    const TRADES: usize = 4;
    for _ in 0..2000 {
        let (people, now) = (People::default(), start());
        let handle = open(&people, "1", now);
        let code = code(&people, &handle, HERE, now);
        let together = Barrier::new(TRADES);
        let trade = || {
            together.wait();
            take(&people, HERE, &code, now)
        };
        let won = std::thread::scope(|s| {
            let trades = [(); TRADES].map(|()| s.spawn(trade));
            trades.map(|t| usize::from(t.join().unwrap().is_some()))
        });
        assert_eq!(won.iter().sum::<usize>(), 1);
        assert_eq!(people.counts(), (1, 0, 1));
    }
}

/// The limits on sign-ins bound the frames too, so there is no other limit.
const _: () = assert!(HANDLES_MAX * FRAMES_MAX <= 1 << 20);

fn kept(people: &People, handle: &str, annex: &str, now: Moment) -> String {
    let id = people.frame_for(handle, annex, now).unwrap();
    id.expose().to_owned()
}

#[test]
fn industry_keeps_one_session_for_a_sign_in_and_an_annex() {
    let (people, now) = (People::default(), start());
    let one = open(&people, "1", now);
    let two = open(&people, "1", now);
    let room = frame(&people, &one, HERE, now);
    let id = kept(&people, &one, HERE, now);
    let others = [
        room.clone(),
        kept(&people, &one, THERE, now),
        kept(&people, &two, HERE, now),
    ];
    for _ in 0..3 {
        assert_eq!(kept(&people, &one, HERE, now), id);
    }
    assert!(!others.contains(&id) && others[1] != others[2]);
    assert_eq!(people.counts(), (2, 0, 4));
    let person = people.frame_person(HERE, &id, now).unwrap();
    let of_handle = people.person(&one, now).unwrap();
    assert_eq!(person.key(), of_handle.key());
    assert!(!people.frame_alive(THERE, &id, now));
    // The annex ends it: the next call has a new one, and the room stays.
    assert!(people.frame_end(HERE, &id));
    let next = kept(&people, &one, HERE, now);
    assert!(next != id && next != room);
    assert!(people.frame_alive(HERE, &room, now) && !people.frame_alive(HERE, &id, now));
}

#[test]
fn a_kept_session_ends_with_its_sign_in() {
    let ends: [fn(&People, &str, &str, Moment); 2] = [
        |people, handle, _, _| people.end(handle),
        |people, handle, _, now| {
            let person = people.person(handle, now).unwrap();
            assert!(people.end_refused(&person, now));
        },
    ];
    for (n, end) in ends.into_iter().enumerate() {
        let (people, now) = (People::default(), start());
        let handle = open(&people, "1", now);
        let second = open(&people, "1", now);
        let other = open(&people, "2", now);
        let ids = [&handle, &second, &other].map(|h| kept(&people, h, HERE, now));
        let key = people.person(&handle, now).unwrap().key().to_owned();
        end(&people, &handle, &key, now);
        // A refused token ends the person's every sign-in; a sign-out its own.
        let lives = ids.map(|id| people.frame_alive(HERE, &id, now));
        assert_eq!(lives, [false, n == 0, true]);
        for odd in [handle.as_str(), "", "person-1", &other[..63]] {
            let refused = people.frame_for(odd, HERE, now).unwrap_err();
            assert_eq!(refused, NoCode::SignedOut);
        }
        let left = if n == 0 { 2 } else { 1 };
        assert_eq!(people.counts(), (left, 0, left));
    }
}

/// Each call keeps the session from being idle, and a look does not. It is
/// never older than a frame of its sign-in may be.
#[test]
fn a_kept_session_has_the_ends_of_every_frame() {
    let (people, start) = (People::default(), start());
    let handle = open(&people, "1", start);
    let id = kept(&people, &handle, HERE, start);
    let idle = FRAME_IDLE.as_secs();
    let then = at(start, idle - 1);
    assert_eq!(kept(&people, &handle, HERE, then), id);
    let last = at(start, 2 * idle - 2);
    assert!(people.frame_alive(HERE, &id, last), "a look");
    let over = at(start, 2 * idle - 1);
    assert!(!people.frame_alive(HERE, &id, over));
    let next = kept(&people, &handle, HERE, over);
    assert_ne!(next, id);
    let age = at(start, FRAME_AGE_MAX.as_secs());
    assert!(!people.frame_alive(HERE, &next, age));
    let refused = people.frame_for(&handle, HERE, age).unwrap_err();
    assert_eq!(refused, NoCode::SignedOut);
}

/// Rooms push the kept session out when it was longest without a call. The
/// next call makes another, within the limit.
#[test]
fn a_kept_session_counts_among_the_frames_of_its_sign_in() {
    let (people, start) = (People::default(), start());
    let handle = open(&people, "1", start);
    let id = kept(&people, &handle, HERE, start);
    for n in 1..=FRAMES_MAX as u64 {
        frame(&people, &handle, HERE, at(start, n));
    }
    let then = at(start, 200);
    assert!(!people.frame_alive(HERE, &id, then));
    assert_ne!(kept(&people, &handle, HERE, then), id);
    assert_eq!(people.counts(), (1, 0, FRAMES_MAX));
}

/// Two first calls at once share a session, and an end at that moment leaves
/// none.
#[test]
fn first_calls_at_once_share_a_session_and_an_end_leaves_none() {
    for ends in [false, true] {
        for _ in 0..1000 {
            let (people, now) = (People::default(), start());
            let handle = open(&people, "1", now);
            let together = Barrier::new(3);
            let ask = || {
                together.wait();
                let id = people.frame_for(&handle, HERE, now).ok()?;
                Some(id.expose().to_owned())
            };
            let (one, two) = std::thread::scope(|s| {
                let (one, two) = (s.spawn(ask), s.spawn(ask));
                together.wait();
                if ends {
                    people.end(&handle);
                }
                (one.join().unwrap(), two.join().unwrap())
            });
            if ends {
                assert_eq!(people.counts(), (0, 0, 0));
                for id in [one, two].into_iter().flatten() {
                    assert!(!people.frame_alive(HERE, &id, now));
                }
            } else {
                assert!(one.is_some() && one == two);
                assert_eq!(people.counts(), (1, 0, 1));
            }
        }
    }
}

#[test]
fn the_word_of_a_kept_session_is_not_printed() {
    let (people, now) = (People::default(), start());
    let handle = open(&people, "1", now);
    let id = people.frame_for(&handle, HERE, now).unwrap();
    let printed = format!("{people:?} {id:?} {:?}", people.frame_for("", HERE, now));
    for hidden in [id.expose(), handle.as_str(), "hush", "person-1", HERE] {
        assert!(!printed.contains(hidden), "{printed}");
    }
}
