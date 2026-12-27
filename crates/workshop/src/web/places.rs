//! The places of the event streams that are open at the people's address.
//!
//! Each holds a connection for as long as it is open, which may be days, and
//! the web server takes [`net::WORKSHOP_MOST`] of those. So the streams of
//! people who are signed in and those of nobody have places apart, and neither
//! takes one of the other's; one account has a share of the people's; and a
//! third of the connections is left. The files of the annexes' views may take
//! 64 of that third ([`annex_view::UNDER_WAY`]), so 64 are sure for the pages
//! and the sign-in. Where the web server takes fewer connections, for want of
//! descriptors, all of these shares are as much smaller ([`App::fit`]).
//!
//! The streams that the Interface's program opens on its socket have none of
//! these places: it opens one for each page of each person and counts them
//! itself. Nor has a stream at the annexes' port, whose connections are
//! counted there.

use std::collections::HashMap;

use super::*;

/// All that people who are signed in have.
const PEOPLE: usize = 192;
/// Those of one account, whatever browsers it is signed in with. Each tab with
/// a page holds one, a hidden one too, a framed view one more, and Obeya one for
/// each person and factory: so twenty tabs have theirs.
const ACCOUNT: usize = 24;
/// From this many on, an account that has none may have one, and no other. So
/// a few with a whole share leave places to many.
const LAST: usize = PEOPLE / 4 * 3;
/// All that callers with no sign-in have together. Nobody tells them apart: they
/// come through one proxy.
const NOBODY: usize = 64;

const _: () = assert!(PEOPLE + NOBODY + annex_view::UNDER_WAY + 64 <= net::WORKSHOP_MOST);

/// The part of `whole` for a web server that takes `connections` at once: all of
/// it where it takes all it was written for, else as much less, and one at the
/// least.
fn part(whole: usize, connections: usize) -> usize {
    (whole * connections / net::WORKSHOP_MOST).max(1)
}

/// How many places there are of each kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shares {
    people: usize,
    account: usize,
    last: usize,
    nobody: usize,
}

impl Shares {
    /// Those of a web server that takes `connections` at once.
    fn of(connections: usize) -> Shares {
        let part = |whole| part(whole, connections);
        Shares {
            people: part(PEOPLE),
            account: part(ACCOUNT),
            last: part(LAST),
            nobody: part(NOBODY),
        }
    }
}

/// Who has a place, and how many.
#[derive(Default)]
pub(super) struct Places(Mutex<Open>);

struct Open {
    shares: Shares,
    nobody: usize,
    people: usize,
    /// Of each account that has one, by [`auth::Person::counted_as`].
    of: HashMap<String, usize>,
}

impl Default for Open {
    fn default() -> Open {
        Open {
            shares: Shares::of(net::WORKSHOP_MOST),
            nobody: 0,
            people: 0,
            of: HashMap::new(),
        }
    }
}

/// Why there is no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Full {
    /// The account has its share.
    Account,
    /// All of the people's are taken.
    People,
    /// All of nobody's are taken.
    Nobody,
}

impl Full {
    /// What the page shows, which asks again by itself.
    pub(super) fn why(self) -> &'static str {
        match self {
            Full::Account => "No more live pages can be open for you just now. Close one.",
            Full::People => "Too many live pages are open. Try again in a moment.",
            Full::Nobody => "Too many live pages are open. Try again in a moment, or sign in.",
        }
    }
}

/// The place of one stream. It is free again when this is dropped.
pub(super) struct Place {
    all: Arc<Places>,
    /// The account's, or nobody's.
    whose: Option<String>,
}

impl Places {
    /// The web server takes `connections` at once.
    fn fit(&self, connections: usize) {
        lock(&self.0).shares = Shares::of(connections);
    }

    /// A place for one more stream of `person`, or of nobody.
    fn take(self: &Arc<Self>, person: Option<&auth::Person>) -> Result<Place, Full> {
        let whose = person.map(auth::Person::counted_as);
        let mut open = lock(&self.0);
        let most = open.shares;
        match &whose {
            None if open.nobody >= most.nobody => return Err(Full::Nobody),
            None => open.nobody += 1,
            Some(whose) => {
                let has = open.of.get(whose).copied().unwrap_or(0);
                if has >= most.account {
                    return Err(Full::Account);
                }
                if open.people >= most.people || (open.people >= most.last && has > 0) {
                    return Err(Full::People);
                }
                open.people += 1;
                open.of.insert(whose.clone(), has + 1);
            }
        }
        drop(open);
        let all = Arc::clone(self);
        Ok(Place { all, whose })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut open = lock(&self.all.0);
        let Some(whose) = &self.whose else {
            open.nobody -= 1;
            return;
        };
        open.people -= 1;
        if let Some(has) = open.of.get_mut(whose) {
            *has -= 1;
            if *has == 0 {
                open.of.remove(whose);
            }
        }
    }
}

/// The body of a stream with its place.
struct Placed {
    body: Out,
    _place: Place,
}

impl Body for Placed {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: StdPin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        StdPin::new(&mut self.body).poll_frame(cx)
    }
}

/// `answer`, which has `place` until its body is gone. What is no stream needs
/// none.
pub(super) fn placed(answer: Response<Out>, place: Place) -> Response<Out> {
    let kind = answer.headers().get(header::CONTENT_TYPE);
    if kind.is_none_or(|k| k != "text/event-stream") {
        return answer;
    }
    answer.map(|body| {
        Out::new(Placed {
            body,
            _place: place,
        })
    })
}

impl App {
    /// The web server takes `connections` at once. Called before it takes the
    /// first, so the streams and the files of the annexes' views leave some to
    /// the pages and the sign-in however few there are.
    pub(super) fn fit(&self, connections: usize) {
        self.stream_places.fit(connections);
        let files = part(annex_view::UNDER_WAY, connections);
        let free = self.view_places.available_permits();
        self.view_places.forget_permits(free.saturating_sub(files));
    }

    /// A place for a stream of `person`, or of nobody, at the people's address.
    pub(super) fn stream_place(&self, person: Option<&auth::Person>) -> Result<Place, Full> {
        self.stream_places.take(person)
    }

    /// The stream that `open` makes for `person`, or for nobody, in a place of
    /// theirs, or the answer where there is none.
    pub(super) fn in_place(
        &self,
        person: Option<&auth::Person>,
        open: impl FnOnce() -> Response<Out>,
    ) -> Response<Out> {
        match self.stream_place(person) {
            Ok(place) => placed(open(), place),
            Err(full) => try_again(full.why()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(login: &str, account: &str) -> auth::Person {
        auth::Person::signed_in(login.into(), account.into(), "made-up".into(), i64::MAX)
    }

    /// Nobody's streams and the people's never take a place of each other, whoever
    /// comes first.
    #[test]
    fn nobody_and_the_people_have_places_apart() {
        for nobody_first in [true, false] {
            let all = Arc::<Places>::default();
            let mut held = Vec::new();
            let nobody = |held: &mut Vec<Place>| {
                held.extend((0..65).map_while(|_| all.take(None).ok()));
                assert_eq!(all.take(None).err(), Some(Full::Nobody));
            };
            if nobody_first {
                nobody(&mut held);
                assert_eq!(held.len(), 64);
            }
            for n in 0..192 {
                let one = person("person", &n.to_string());
                held.push(all.take(Some(&one)).expect("a place of the people's"));
            }
            let late = person("person", "late");
            assert_eq!(all.take(Some(&late)).err(), Some(Full::People));
            if !nobody_first {
                nobody(&mut held);
            }
            assert_eq!(held.len(), 256);
            drop(held);
            let open = lock(&all.0);
            assert_eq!((open.nobody, open.people, open.of.len()), (0, 0, 0));
        }
    }

    /// Six accounts with a whole share leave a place to each of 48 others.
    #[test]
    fn an_account_has_24_and_the_last_go_to_who_has_none() {
        let all = Arc::<Places>::default();
        let mut held = Vec::new();
        for n in 0..54 {
            let one = person("person", &n.to_string());
            let from = held.len();
            held.extend((0..25).map_while(|_| all.take(Some(&one)).ok()));
            assert_eq!(held.len() - from, if n < 6 { 24 } else { 1 }, "{n}");
        }
        assert_eq!(held.len(), 192);
    }

    /// With 1024 descriptors the web server takes 256 connections, and the shares
    /// are two thirds of the whole ones. The fewest it ever takes leave a place to
    /// everybody.
    #[test]
    fn fewer_connections_have_smaller_shares() {
        let shares = |people, account, last, nobody| Shares {
            people,
            account,
            last,
            nobody,
        };
        assert_eq!(Shares::of(384), shares(192, 24, 144, 64));
        assert_eq!(Shares::of(256), shares(128, 16, 96, 42));
        assert_eq!(Shares::of(net::CONNECTIONS_LEAST), shares(8, 1, 6, 2));
        for connections in net::CONNECTIONS_LEAST..=net::WORKSHOP_MOST {
            let of = Shares::of(connections);
            assert!(of.account <= of.last && of.last <= of.people, "{of:?}");
            assert!(of.people + of.nobody <= connections / 3 * 2 + 2, "{of:?}");
        }
        for (connections, files, left) in
            [(384, 64, 64), (256, 42, 44), (net::CONNECTIONS_LEAST, 2, 4)]
        {
            let d = testing::TestDir::new("workshop-places-fit");
            let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
            let app = App::new(store, broadcast::channel(16).0, Vec::new());
            // Once more changes nothing.
            app.fit(connections);
            app.fit(connections);
            assert_eq!(app.view_places.available_permits(), files, "{connections}");
            let of = lock(&app.stream_places.0).shares;
            assert_eq!(connections - of.people - of.nobody - files, left);
        }

        let all = Arc::<Places>::default();
        all.fit(256);
        let mut held = Vec::new();
        for n in 0..38 {
            let one = person("person", &n.to_string());
            let from = held.len();
            held.extend((0..25).map_while(|_| all.take(Some(&one)).ok()));
            assert_eq!(held.len() - from, if n < 6 { 16 } else { 1 }, "{n}");
        }
        assert_eq!(held.len(), 128);
        held.extend((0..65).map_while(|_| all.take(None).ok()));
        assert_eq!(held.len(), 128 + 42);
    }

    /// The guide says the numbers above.
    #[test]
    fn the_guide_says_the_places() {
        let guide = concat!(env!("CARGO_MANIFEST_DIR"), "/../../deploy/README.md");
        let guide = std::fs::read_to_string(guide).unwrap();
        let guide = guide.split_whitespace().collect::<Vec<_>>().join(" ");
        let left = net::WORKSHOP_MOST - PEOPLE - NOBODY;
        let files = annex_view::UNDER_WAY;
        for says in [
            format!("are at most {PEOPLE}, and {ACCOUNT} of one account"),
            format!("From {LAST} on, only an account with no live page open gets one more."),
            format!("everybody else are {NOBODY} together"),
            format!("{left} connections are left for all other calls, {files} of them at the most"),
        ] {
            assert!(guide.contains(&says), "{says}");
        }
    }

    /// An account is known by its number, so another login gives it no other
    /// share. Where there is no number the login says it, in any case, and no
    /// login is some account's number.
    #[test]
    fn a_share_is_an_account_s() {
        let all = Arc::<Places>::default();
        let held: Vec<_> = (0..24)
            .map(|_| all.take(Some(&person("person-1", "7"))).unwrap())
            .collect();
        let again = all.take(Some(&person("person-one", "7")));
        assert_eq!(again.err(), Some(Full::Account));
        assert!(all.take(Some(&person("person-1", "8"))).is_ok());
        assert!(all.take(Some(&person("7", ""))).is_ok());
        drop(held);
        let _held: Vec<_> = (0..24)
            .map(|_| all.take(Some(&person("person-2", ""))).unwrap())
            .collect();
        let again = all.take(Some(&person("Person-2", "")));
        assert_eq!(again.err(), Some(Full::Account));
    }

    /// An answer that is no stream leaves its place at once.
    #[test]
    fn a_refusal_holds_no_place() {
        let all = Arc::<Places>::default();
        let answer = placed(not_found(), all.take(None).unwrap());
        assert_eq!(lock(&all.0).nobody, 0);
        drop(answer);
    }
}
