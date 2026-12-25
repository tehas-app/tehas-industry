//! The factory reads of the calls: who shares one, who is told what where
//! there is no place, and that every program of the gate has one.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use factory_api::factory::{AnswerAsk, AnswerOutcome, Choice, QuestionOutcome};
use tokio::sync::Semaphore;
use tokio::time::Instant;
use workshop_sync::{Answering, By, FactoryReads, Floor, GatePlace as Place, Places, Unread};

const BOUND: Duration = Duration::from_secs(5);

/// A floor whose questions answer when they are let.
struct Slow {
    asked: AtomicUsize,
    let_go: Semaphore,
}

type Fut<'a, T> = std::pin::Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

impl Floor for Slow {
    fn status<'a>(&'a self, _: &'a str, _: Place) -> Fut<'a, factory_api::Status> {
        panic!("a read that falls over")
    }
    fn history<'a>(&'a self, _: &'a str, _: u64, place: Place) -> Fut<'a, factory_api::History> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.let_go.acquire().await.unwrap().forget();
            drop(place);
            factory_api::History::parse(r#"{"api": 1, "runs": []}"#).map_err(|e| e.to_string())
        })
    }
    fn skills<'a>(
        &'a self,
        _: &'a str,
        _: factory_api::ChatHost,
        _: Place,
    ) -> Fut<'a, factory_api::PluginSkills> {
        Box::pin(async { Err("not asked here".to_owned()) })
    }
    fn question<'a>(&'a self, _: &'a str, _: u64, place: Place) -> Fut<'a, QuestionOutcome> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.let_go.acquire().await.unwrap().forget();
            drop(place);
            Ok(QuestionOutcome::NothingWaits)
        })
    }
    fn answer<'a>(&'a self, _: &'a str, _: &'a AnswerAsk, _: Place) -> Answering<'a> {
        Box::pin(async { Ok(AnswerOutcome::Recorded { replaced: false }) })
    }
}

struct Stand {
    floor: Arc<Slow>,
    reads: Arc<FactoryReads>,
    places: Arc<Places>,
}

fn stand() -> Stand {
    let floor = Arc::new(Slow {
        asked: AtomicUsize::new(0),
        let_go: Semaphore::new(0),
    });
    let places = Arc::<Places>::default();
    let reads = FactoryReads::new(Arc::clone(&floor) as Arc<dyn Floor>, Arc::clone(&places));
    Stand {
        floor,
        reads: Arc::new(reads),
        places,
    }
}

type Asked = tokio::task::JoinHandle<Result<QuestionOutcome, Unread>>;

impl Stand {
    fn ask(&self, who: &str, factory: &str, n: u64) -> Asked {
        let (reads, by, f) = (
            Arc::clone(&self.reads),
            By::person(who.to_owned()),
            factory.to_owned(),
        );
        tokio::spawn(async move { reads.question(&by, &f, n, BOUND).await })
    }

    fn asked(&self) -> usize {
        self.floor.asked.load(Ordering::SeqCst)
    }

    /// Every place of the people taken, by others.
    fn full(&self) -> Vec<Place> {
        let one = |n: usize| {
            self.places
                .take(&By::person(format!("other-{n}")), Some(&format!("f-{n}")))
        };
        (0..100).filter_map(|n| one(n).ok()).collect()
    }
}

async fn a_moment() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

/// The same question at the same time is one read, whoever asks; another
/// ticket is another, and so is the same once the first has ended.
#[tokio::test(start_paused = true)]
async fn who_asks_the_same_at_once_shares_one_read() {
    let s = stand();
    let same: Vec<_> = (0..20)
        .map(|n| s.ask(&format!("person-{n}"), "acme", 7))
        .collect();
    let other = s.ask("person-1", "acme", 8);
    a_moment().await;
    assert_eq!(s.asked(), 2);
    s.floor.let_go.add_permits(2);
    for one in same.into_iter().chain([other]) {
        assert_eq!(one.await.unwrap(), Ok(QuestionOutcome::NothingWaits));
    }
    let again = s.ask("person-1", "acme", 7);
    a_moment().await;
    assert_eq!(s.asked(), 3);
    s.floor.let_go.add_permits(1);
    assert!(again.await.unwrap().is_ok());
}

/// A read goes on where its callers have gone or no longer wait, and whoever
/// asks again meanwhile has it.
#[tokio::test(start_paused = true)]
async fn a_read_goes_on_without_its_callers() {
    let s = stand();
    let gone = s.ask("person-1", "acme", 7);
    a_moment().await;
    gone.abort();
    assert_eq!(
        s.ask("person-2", "acme", 7).await.unwrap(),
        Err(Unread::Late)
    );
    let next = s.ask("person-3", "acme", 7);
    a_moment().await;
    s.floor.let_go.add_permits(1);
    assert!(next.await.unwrap().is_ok());
    assert_eq!(s.asked(), 1);
}

/// Its place comes back when the read has ended, and not when its caller has
/// gone or no longer waits.
#[tokio::test(start_paused = true)]
async fn a_read_keeps_its_place_until_it_has_ended() {
    let s = stand();
    let gone = s.ask("person-1", "acme", 7);
    let late = s.ask("person-1", "acme", 8);
    a_moment().await;
    gone.abort();
    assert_eq!(late.await.unwrap(), Err(Unread::Late));
    let me = By::person("person-1".to_owned());
    let take = || s.places.take(&me, Some("acme")).ok();
    let third = take();
    assert!(third.is_some());
    assert!(take().is_none(), "a read that runs gave its place back");
    s.floor.let_go.add_permits(1);
    a_moment().await;
    let first = take();
    assert!(first.is_some());
    assert!(take().is_none(), "the other one runs still");
    s.floor.let_go.add_permits(1);
    a_moment().await;
    assert!(take().is_some());
}

/// Without a place in two seconds a caller is told that it is busy, and
/// nothing was asked; one whose question runs already needs none.
#[tokio::test(start_paused = true)]
async fn without_a_place_nothing_is_asked() {
    let s = stand();
    let runs = s.ask("person-1", "acme", 7);
    a_moment().await;
    let full = s.full();
    let begun = Instant::now();
    let me = By::person("person-2".to_owned());
    let ask = AnswerAsk::new(8, Choice::Retry, "person-2").unwrap();
    let (view, now, answer) = tokio::join!(
        s.reads.question(&me, "acme", 8, BOUND),
        s.reads.question_now(&me, "acme", 7, BOUND),
        s.reads.answer(&me, "acme", &ask),
    );
    assert_eq!((view, now), (Err(Unread::Busy), Err(Unread::Busy)));
    assert!(answer.is_none());
    assert_eq!(begun.elapsed().as_secs(), 2);
    assert_eq!(s.asked(), 1);
    let shares = s.ask("person-2", "acme", 7);
    a_moment().await;
    s.floor.let_go.add_permits(1);
    assert!(shares.await.unwrap().is_ok());
    assert!(runs.await.unwrap().is_ok());
    // A place that comes back goes to who waits.
    let waits = s.ask("person-2", "acme", 8);
    a_moment().await;
    assert_eq!(s.asked(), 2, "the first has given its place back");
    drop(full);
    s.floor.let_go.add_permits(1);
    assert!(waits.await.unwrap().is_ok());
}

/// A factory that hangs is late for who asked it. Who found no place there is
/// told that it was not asked, and the others have room.
#[tokio::test(start_paused = true)]
async fn a_factory_that_hangs_is_late_and_then_not_asked() {
    let s = stand();
    let hang: Vec<_> = (0..5)
        .map(|n| s.ask(&format!("person-{n}"), "acme", n))
        .collect();
    let other = s.ask("person-9", "other", 1);
    a_moment().await;
    let ask = AnswerAsk::new(9, Choice::Retry, "person-8").unwrap();
    let me = By::person("person-8".to_owned());
    let press = s.reads.answer(&me, "acme", &ask);
    assert!(press.await.is_none(), "nothing was sent");
    let mut said = Vec::new();
    for one in hang {
        said.push(one.await.unwrap());
    }
    let last = said.pop().unwrap();
    assert_eq!(said, vec![Err(Unread::Late); 4]);
    assert_eq!(last, Err(Unread::NotAsked));
    assert_eq!(s.asked(), 5, "four of the one, one of the other");
    assert_eq!(other.await.unwrap(), Err(Unread::Late));
}

/// Who had to wait for a place, and whose read then does not end in what is left
/// of their time, is not told that the factory is late. They wait no longer
/// than anybody.
#[tokio::test(start_paused = true)]
async fn a_wait_for_a_place_is_no_lateness_of_the_factory() {
    let s = stand();
    for now in [false, true] {
        let at = |n| {
            s.places
                .take(&By::person(format!("other-{n}")), Some("acme"))
        };
        let full: Vec<_> = (0..100).map_while(|n| at(n).ok()).collect();
        let (reads, begun) = (Arc::clone(&s.reads), Instant::now());
        let waits = tokio::spawn(async move {
            let me = By::person("person-1".to_owned());
            match now {
                true => reads.question_now(&me, "acme", 7, BOUND).await,
                false => reads.question(&me, "acme", 7, BOUND).await,
            }
        });
        tokio::time::sleep(Duration::from_millis(1800)).await;
        drop(full);
        assert_eq!(waits.await.unwrap(), Err(Unread::Waited), "{now}");
        assert_eq!(begun.elapsed().as_secs(), 5, "{now}");
        // The read goes on, and who asks with no wait hears of the factory.
        if !now {
            let next = s.ask("person-2", "acme", 7).await.unwrap();
            assert_eq!(next, Err(Unread::Late));
        }
        s.floor.let_go.add_permits(1);
        a_moment().await;
    }
}

/// Who asks after an answer does not share a read of the question that began
/// before it, and shares the one that began after.
#[tokio::test(start_paused = true)]
async fn after_an_answer_the_question_is_read_anew() {
    let s = stand();
    let before = s.ask("person-1", "acme", 7);
    a_moment().await;
    let ask = AnswerAsk::new(7, Choice::Retry, "person-2").unwrap();
    let me = By::person("person-2".to_owned());
    let answered = s.reads.answer(&me, "acme", &ask).await;
    assert!(matches!(answered, Some(Ok(_))));
    let after = s.ask("person-2", "acme", 7);
    a_moment().await;
    assert_eq!(s.asked(), 2);
    // The end of the first leaves the second in its place.
    s.floor.let_go.add_permits(1);
    assert!(before.await.unwrap().is_ok());
    let shares = s.ask("person-3", "acme", 7);
    a_moment().await;
    assert_eq!(s.asked(), 2);
    s.floor.let_go.add_permits(1);
    assert!(after.await.unwrap().is_ok());
    assert!(shares.await.unwrap().is_ok());
}

/// Whoever shares a read has it as old as it is, and not as young as their
/// own question.
#[tokio::test]
async fn a_shared_answer_is_as_old_as_its_read() {
    let s = stand();
    let ask = |who: &str| {
        let (reads, by) = (Arc::clone(&s.reads), By::person(who.to_owned()));
        tokio::spawn(async move { reads.history(&by, "acme", 7, BOUND).await })
    };
    let begun = net::now();
    let first = ask("person-1");
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let joins = ask("person-2");
    a_moment().await;
    s.floor.let_go.add_permits(1);
    let (first, joins) = (first.await.unwrap().unwrap(), joins.await.unwrap().unwrap());
    assert_eq!(s.asked(), 1);
    assert_eq!(first.at, joins.at);
    assert!(joins.at - begun <= 1, "{} after {begun}", joins.at);
}

/// A press asks for itself: a view's read that began before it could hold
/// the question of before.
#[tokio::test(start_paused = true)]
async fn a_press_does_not_share_the_read_of_a_view() {
    let s = stand();
    let view = s.ask("person-1", "acme", 7);
    a_moment().await;
    s.floor.let_go.add_permits(2);
    let me = By::person("person-1".to_owned());
    assert!(s.reads.question_now(&me, "acme", 7, BOUND).await.is_ok());
    assert!(view.await.unwrap().is_ok());
    assert_eq!(s.asked(), 2);
}

/// A read whose task falls over is a failed one, and the next begins anew.
#[tokio::test]
async fn a_read_that_falls_over_is_a_failed_one() {
    let s = stand();
    for _ in 0..2 {
        let got = s.reads.status(&By::Own, "acme", BOUND).await;
        assert!(matches!(got, Err(Unread::Failed(_))), "{got:?}");
    }
}
