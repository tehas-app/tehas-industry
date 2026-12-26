//! What a press is answered while it is not known whether its person may read
//! the factory. A press on a factory waits for the code host then, and one on a
//! name that is no factory's could be answered at once. So neither tells which
//! it is: both have one answer, after the same time, as long as the right to
//! some factory is not known. [`App::press_gate`] is the one gate of the
//! presses, of both doors.
//!
//! The code host is asked nothing for a name that is no factory's. A press on
//! one waits for the questions under way about its person, and where there are
//! none as long as the last one took that got no word. What is left between the
//! two is taken away by [`STEP`].
//!
//! Times that still differ, each left because a plain GET of the factory's page
//! tells the same person the same:
//!
//! - Nothing was asked about the person before, and the first question fails
//!   slowly: a factory is told when it ended, a name that is none after one step.
//! - A second press beside the first: on a factory it waits for the question that
//!   the first one asks, and a name that is none asks nothing to wait for.
//! - A token the code host takes no more: a factory says so at once, since its
//!   question is refused, and a name that is none is in doubt.
//! - A factory without a chat, for who is not on its list: nothing is there, at
//!   once, while a name that is none is in doubt.

use std::collections::HashMap;

use tokio::time::Instant;

use super::reader::{READS_ASKING, in_doubt, is_doubt};
use super::{
    App, Arc, Duration, Mutex, Out, Response, StatusCode, auth, lock, replied, ticket_acts,
};

/// A press in doubt is refused when a whole number of these is over since it
/// came. More than a code host that fails at once takes to say so.
const STEP: Duration = Duration::from_secs(1);
/// How many presses of one person wait for a right at once. The next is refused
/// at once, whatever its name is, so that nobody holds the connections of others
/// with names they made up.
pub(super) const AT_ONCE: usize = 16;

/// The presses that wait for a right, by [`auth::Person::counted_as`].
#[derive(Default)]
pub(super) struct Waiting(Mutex<HashMap<String, usize>>);

/// The place of one of them. Free when this is dropped.
struct Place<'a> {
    all: &'a Waiting,
    whom: String,
}

impl Waiting {
    fn enter(&self, person: &auth::Person) -> Option<Place<'_>> {
        let whom = person.counted_as();
        let mut all = lock(&self.0);
        let own = all.entry(whom.clone()).or_default();
        if *own >= AT_ONCE {
            return None;
        }
        *own += 1;
        Some(Place { all: self, whom })
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut all = lock(&self.all.0);
        if let Some(own) = all.get_mut(&self.whom) {
            *own -= 1;
            if *own == 0 {
                all.remove(&self.whom);
            }
        }
    }
}

/// The one refusal of a press in doubt. It says nothing of why: one repository
/// may fail in another way than the next.
pub(super) fn refused() -> Response<Out> {
    let why = "What your account may do could not be checked. Try again in a moment.";
    in_doubt(super::error(StatusCode::BAD_GATEWAY, why))
}

impl App {
    /// [`App::read_gate`] for a press on `f`, whether there is such a factory or
    /// not. A right that is known is answered as there, at once, and a yes that
    /// comes lets the press by as soon as it is here.
    pub(crate) async fn press_gate(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
    ) -> Option<Response<Out>> {
        let came = Instant::now();
        let known = lock(&self.board.known).clone();
        let there = known.repos.contains_key(f);
        let to_come = match there {
            true => self.word(person, f).is_none(),
            false => !known.factories.contains(f) && self.lacks_a_word(person),
        };
        if !to_come {
            return self.read_gate(person, f).await;
        }
        let Some(_place) = self.waiting.enter(person) else {
            return Some(refused());
        };
        let said = match there {
            true => self.read_gate(person, f).await,
            false => Some(self.press_on_none(person).await),
        };
        match said {
            Some(r) if is_doubt(&r) => Some(self.told_in_doubt(person, came).await),
            // The wait can outlast the sign-in.
            said => self.signed_out(person).or(said),
        }
    }

    /// What a press on a name that is no factory's is answered, once the time is
    /// over that one on a factory waits for the code host.
    async fn press_on_none(&self, person: &auth::Person) -> Response<Out> {
        match self.rights.under_way(person) {
            none if none.is_empty() => tokio::time::sleep(self.rights.took(person)).await,
            turns => over(turns, Instant::now()).await,
        }
        match self.lacks_a_word(person) {
            true => refused(),
            false => super::error(StatusCode::NOT_FOUND, super::NOTHING_HERE),
        }
    }

    /// The refusal of a press that `came` then and is in doubt, when it is time to
    /// say it: no question about its person is under way, since those of two
    /// factories end at different times. One whose sign-in ended meanwhile is told
    /// that.
    pub(super) async fn told_in_doubt(
        &self,
        person: &auth::Person,
        came: Instant,
    ) -> Response<Out> {
        over(self.rights.under_way(person), came).await;
        let steps = came.elapsed().as_secs() / STEP.as_secs() + 1;
        tokio::time::sleep_until(came + STEP * u32::try_from(steps).unwrap_or(u32::MAX)).await;
        self.signed_out(person).unwrap_or_else(refused)
    }

    /// The refusal of a person whose sign-in has ended, in the words of one that
    /// the code host takes no more.
    fn signed_out(&self, person: &auth::Person) -> Option<Response<Out>> {
        self.auth.get()?;
        let r = ticket_acts::signed_out();
        let refused = || replied(r.status, StatusCode::UNAUTHORIZED, &r.body);
        (!self.is_signed_in(person)).then(refused)
    }

    /// Whether it is not known of some factory if `person` may read it. One that
    /// is open to anyone is no secret, and nobody asks for it.
    fn lacks_a_word(&self, person: &auth::Person) -> bool {
        let known = lock(&self.board.known).clone();
        let mut asked = known.repos.keys();
        asked.any(|f| self.word(person, f).is_none() && !self.open_to_anyone(f))
    }
}

/// Waits until the questions of `turns` are over, but no longer than one may take
/// `from` then on.
async fn over(turns: Vec<Arc<tokio::sync::Mutex<()>>>, from: Instant) {
    for turn in turns {
        let _ = tokio::time::timeout_at(from + READS_ASKING, turn.lock()).await;
    }
}

#[cfg(test)]
mod tests {
    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};

    use super::super::reader::tests::shop;
    use super::*;

    /// A signed-in person, and a workshop whose code host fails at once.
    fn failing(d: &testing::TestDir) -> (Arc<App>, auth::Person) {
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let world = World::new().private().person(person.key(), "person-1");
        let facts = Op::CodeHost(CodeHostOp::Facts);
        let site = Faulty::new(FakeSite::new(&world)).on(facts, Fault::Timeout);
        let (app, auth) = shop(d, site);
        auth.session_for(person.clone(), super::super::now())
            .unwrap();
        (app, person)
    }

    /// The status and the time of a press on `f`.
    async fn press(app: &Arc<App>, person: &auth::Person, f: &str) -> (u16, Duration) {
        let came = Instant::now();
        let refused = app.press_gate(person, f).await.unwrap();
        (refused.status().as_u16(), came.elapsed())
    }

    /// The question about one factory fails at once while that about another is
    /// under way: a press is told when both are over, whatever its name is.
    #[tokio::test]
    async fn a_doubt_is_told_when_no_question_is_under_way() {
        let d = testing::TestDir::new("in-doubt-ends");
        let (app, person) = failing(&d);
        let mut told = Vec::new();
        for f in ["acme-web", "no-such"] {
            let slow = app.rights.turn("acme-api", &person).await;
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(2300)).await;
                drop(slow);
            });
            let (status, after) = press(&app, &person, f).await;
            told.push((status, after.as_secs()));
        }
        assert_eq!(told, [(502, 3), (502, 3)]);
    }

    /// A question that does not end holds no press for ever.
    #[tokio::test]
    async fn a_doubt_is_told_though_a_question_goes_on() {
        let d = testing::TestDir::new("in-doubt-bound");
        let (app, person) = failing(&d);
        // The question of the factory is asked and kept before the clock stands.
        assert_eq!(press(&app, &person, "acme-web").await.0, 502);
        let _slow = app.rights.turn("acme-api", &person).await;
        tokio::time::pause();
        let (status, after) = press(&app, &person, "no-such").await;
        assert_eq!((status, after.as_secs()), (502, READS_ASKING.as_secs() + 1));
    }

    /// A factory that is open to anyone is no secret: that nobody asked whether a
    /// person may read it puts no other name in doubt.
    #[tokio::test]
    async fn a_public_factory_puts_no_name_in_doubt() {
        let d = testing::TestDir::new("in-doubt-public");
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let world = World::new().person(person.key(), "person-1");
        let (app, auth) = shop(&d, FakeSite::new(&world));
        auth.session_for(person.clone(), super::super::now())
            .unwrap();
        assert_eq!(press(&app, &person, "no-such").await.0, 502);
        app.read_public_words(&app.tickets.get().unwrap().sites)
            .await;
        assert_eq!(press(&app, &person, "no-such").await.0, 404);
    }

    /// A sign-in that ended while a press on a name that is none waited is told as
    /// on a factory.
    #[tokio::test]
    async fn a_sign_in_that_ends_meanwhile_is_told_on_any_name() {
        let d = testing::TestDir::new("in-doubt-signed-out");
        let (app, person) = failing(&d);
        let auth = app.auth.get().unwrap();
        auth.end_sign_in(&person, super::super::now());
        assert_eq!(press(&app, &person, "no-such").await.0, 401);
    }

    /// One more person of `app`, signed in.
    fn sign_in(app: &App, login: &str, account: &str) -> auth::Person {
        let (login, account) = (login.to_owned(), account.to_owned());
        let person = auth::Person::signed_in(login, account, "made-up".into(), i64::MAX);
        let auth = app.auth.get().unwrap();
        auth.session_for(person.clone(), super::super::now())
            .unwrap();
        person
    }

    /// As many presses of `person` as wait at once, once they all do.
    async fn all_wait(
        app: &Arc<App>,
        person: &auth::Person,
    ) -> tokio::task::JoinSet<(u16, Duration)> {
        let mut all = tokio::task::JoinSet::new();
        for _ in 0..AT_ONCE {
            let (app, person) = (Arc::clone(app), person.clone());
            all.spawn(async move { press(&app, &person, "no-such").await });
        }
        while lock(&app.waiting.0).values().sum::<usize>() < AT_ONCE {
            tokio::task::yield_now().await;
        }
        all
    }

    /// The presses of one account have one share under all its logins, and leave
    /// another account of the same login its own. One without a number has that of
    /// its login, which is no account's though it be all digits.
    #[tokio::test]
    async fn an_account_has_one_share_whatever_its_login() {
        let d = testing::TestDir::new("in-doubt-account");
        let (app, _) = failing(&d);
        let first = sign_in(&app, "person-1", "7");
        let renamed = sign_in(&app, "person-2", "7");
        let waiting = all_wait(&app, &first).await;
        let (status, after) = press(&app, &renamed, "no-such").await;
        assert_eq!(status, 502);
        assert!(after < STEP, "it waited too");
        waiting.join_all().await;
        for (login, account) in [("person-1", "8"), ("person-1", ""), ("7", "")] {
            let other = sign_in(&app, login, account);
            let waiting = all_wait(&app, &first).await;
            let (status, after) = press(&app, &other, "no-such").await;
            assert_eq!(status, 502);
            assert!(after >= STEP, "no place for {login:?} of {account:?}");
            waiting.join_all().await;
        }
        // The share is free again, for the other login too.
        assert!(press(&app, &renamed, "no-such").await.1 >= STEP);
    }

    /// A press whose browser leaves gives its place back, and one that panics.
    #[tokio::test]
    async fn a_press_that_breaks_off_gives_its_place_back() {
        let d = testing::TestDir::new("in-doubt-breaks-off");
        let (app, _) = failing(&d);
        let person = sign_in(&app, "person-1", "7");
        all_wait(&app, &person).await.shutdown().await;
        assert!(lock(&app.waiting.0).is_empty(), "they left");
        for _ in 0..AT_ONCE {
            let (app, person) = (Arc::clone(&app), person.clone());
            let breaks = tokio::spawn(async move {
                let _place = app.waiting.enter(&person).unwrap();
                panic!("a press that panics");
            });
            assert!(breaks.await.unwrap_err().is_panic());
        }
        assert!(lock(&app.waiting.0).is_empty(), "they panicked");
        // So the next one waits as the first did.
        let (status, after) = press(&app, &person, "no-such").await;
        assert_eq!(status, 502);
        assert!(after >= STEP);
    }

    /// So many presses of a person wait at once, by a login in whatever letters
    /// where there is no number, and each gives its place back.
    #[test]
    fn a_person_has_their_places_and_no_more() {
        let of = |login: &str| {
            auth::Person::signed_in(login.into(), String::new(), "made-up".into(), i64::MAX)
        };
        let all = Waiting::default();
        let mut own: Vec<_> = (0..AT_ONCE).map(|_| all.enter(&of("person-1"))).collect();
        assert!(own.iter().all(Option::is_some));
        assert!(all.enter(&of("Person-1")).is_none());
        assert!(all.enter(&of("person-2")).is_some());
        own.pop();
        assert!(all.enter(&of("person-1")).is_some());
        own.clear();
        assert!(lock(&all.0).is_empty());
    }
}
