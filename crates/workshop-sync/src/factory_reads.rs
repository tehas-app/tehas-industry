//! The reads of the factories a call to the workshop needs, each of which runs
//! a program (the gate, over ssh) and has a [`Place`] for it. A caller that
//! finds none in time is told so ([`Unread::Busy`]).
//!
//! Callers that ask the same at the same moment share one read, whoever they
//! are: what a factory says does not depend on who asks, and who may ask is
//! settled before. They share it only once it runs, so nobody waits in
//! another's queue, and it runs to its end also where they have gone: whoever
//! asks again meanwhile has it. After a person's answer nobody shares the
//! question's read that began before it.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use factory_api::factory::{AnswerAsk, AnswerOutcome, QuestionOutcome};
use factory_api::{ChatHost, History, PluginSkills, Status};
use gate_client::{By, NoPlace, PLACE_WAIT, Place, Places};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::ports::{AnswerFault, Floor};

/// Why a read gave nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// Every place was taken: nothing was asked of the factory.
    Busy,
    /// The factory has as many reads open as it may, or its caller there: it
    /// was not asked either.
    NotAsked,
    /// Its caller had waited for a place, and the read was not done in what was
    /// left of the caller's time. It says nothing of the factory.
    Waited,
    /// The factory did not answer in time.
    Late,
    /// The read failed, with the reason for the log.
    Failed(String),
}

impl From<NoPlace> for Unread {
    fn from(why: NoPlace) -> Unread {
        match why {
            NoPlace::Full => Unread::Busy,
            NoPlace::Factory => Unread::NotAsked,
        }
    }
}

/// What a read gives, once it has.
type Told<V> = watch::Receiver<Option<Result<V, String>>>;
type Run<V> = std::pin::Pin<Box<dyn Future<Output = Result<V, String>> + Send>>;

/// A read that runs, and when it began, in Unix seconds.
#[derive(Clone)]
struct Running<V> {
    told: Told<V>,
    at: i64,
}

/// The reads of one kind that run now, by what they ask.
struct Runs<K, V>(Arc<Mutex<HashMap<K, Running<V>>>>);

impl<K, V> Default for Runs<K, V> {
    fn default() -> Runs<K, V> {
        Runs(Arc::default())
    }
}

impl<K, V> Runs<K, V>
where
    K: Eq + Hash + Clone + Send + 'static,
    V: Clone + Send + Sync + 'static,
{
    /// The read of `key` that runs now, or the one that `begin` gives.
    fn join(
        &self,
        key: &K,
        begin: impl FnOnce() -> Result<Run<V>, NoPlace>,
    ) -> Result<Running<V>, NoPlace> {
        let mut runs = lock(&self.0);
        // One whose task is gone answers nobody.
        if let Some(run) = runs.get(key).filter(|r| r.told.has_changed().is_ok()) {
            return Ok(run.clone());
        }
        let at = net::now();
        let run = begin()?;
        let (tell, told) = watch::channel(None);
        let running = Running { told, at };
        runs.insert(key.clone(), running.clone());
        drop(runs);
        let own = running.told.clone();
        let (runs, key) = (Arc::clone(&self.0), key.clone());
        tokio::spawn(async move {
            let got = run.await;
            // Taken out first: who asks from here on has a new read. Another
            // one may stand there where this was forgotten.
            let mut runs = lock(&runs);
            if runs.get(&key).is_some_and(|r| r.told.same_channel(&own)) {
                runs.remove(&key);
            }
            drop(runs);
            tell.send_replace(Some(got));
        });
        Ok(running)
    }

    /// Nobody shares the read of `key` that runs now from here on. It goes on
    /// for those who wait for it.
    fn forget(&self, key: &K) {
        lock(&self.0).remove(key);
    }
}

/// A factory's reads for the calls to the workshop, and a person's answer to it.
pub struct FactoryReads {
    floor: Arc<dyn Floor>,
    places: Arc<Places>,
    status: Runs<String, Status>,
    history: Runs<(String, u64), History>,
    skills: Runs<(String, &'static str), PluginSkills>,
    question: Runs<(String, u64), QuestionOutcome>,
}

/// What a factory said, and when it was asked, in Unix seconds: whoever shares
/// a read has it as old as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said<V> {
    pub got: V,
    pub at: i64,
}

impl FactoryReads {
    /// The reads of `floor`, with a place among `places` for each.
    pub fn new(floor: Arc<dyn Floor>, places: Arc<Places>) -> FactoryReads {
        FactoryReads {
            floor,
            places,
            status: Runs::default(),
            history: Runs::default(),
            skills: Runs::default(),
            question: Runs::default(),
        }
    }

    /// [`Floor::status`] of `factory`, for `by`, within `bound`.
    pub async fn status(
        &self,
        by: &By,
        factory: &str,
        bound: Duration,
    ) -> Result<Said<Status>, Unread> {
        let start = |place| {
            let (floor, f) = (Arc::clone(&self.floor), factory.to_owned());
            Box::pin(async move { floor.status(&f, place).await }) as Run<_>
        };
        let key = factory.to_owned();
        self.read(&self.status, key, (by, factory), bound, start)
            .await
    }

    /// [`Floor::history`] of ticket `n`.
    pub async fn history(
        &self,
        by: &By,
        factory: &str,
        n: u64,
        bound: Duration,
    ) -> Result<Said<History>, Unread> {
        let start = |place| {
            let (floor, f) = (Arc::clone(&self.floor), factory.to_owned());
            Box::pin(async move { floor.history(&f, n, place).await }) as Run<_>
        };
        let key = (factory.to_owned(), n);
        self.read(&self.history, key, (by, factory), bound, start)
            .await
    }

    /// [`Floor::skills`] for `chat`.
    pub async fn skills(
        &self,
        by: &By,
        factory: &str,
        chat: ChatHost,
        bound: Duration,
    ) -> Result<Said<PluginSkills>, Unread> {
        let start = |place| {
            let (floor, f) = (Arc::clone(&self.floor), factory.to_owned());
            Box::pin(async move { floor.skills(&f, chat, place).await }) as Run<_>
        };
        let key = (factory.to_owned(), chat.word());
        self.read(&self.skills, key, (by, factory), bound, start)
            .await
    }

    /// [`Floor::question`] of ticket `n`, for a view of it.
    pub async fn question(
        &self,
        by: &By,
        factory: &str,
        n: u64,
        bound: Duration,
    ) -> Result<QuestionOutcome, Unread> {
        let start = |place| self.ask(factory, n, place);
        let key = (factory.to_owned(), n);
        let read = self.read(&self.question, key, (by, factory), bound, start);
        Ok(read.await?.got)
    }

    /// The same for a press, which is held to the question that waits now: a
    /// read that began before it is not taken for it.
    pub async fn question_now(
        &self,
        by: &By,
        factory: &str,
        n: u64,
        bound: Duration,
    ) -> Result<QuestionOutcome, Unread> {
        let end = Instant::now() + bound;
        let (place, late) = match self.places.take(by, Some(factory)) {
            Ok(place) => (place, Unread::Late),
            Err(_) => {
                let place = self.places.wait(by, factory, bound).await?;
                (place, Unread::Waited)
            }
        };
        let run = self.ask(factory, n, place);
        match tokio::time::timeout_at(end, run).await {
            Ok(got) => got.map_err(Unread::Failed),
            Err(_) => Err(late),
        }
    }

    fn ask(&self, factory: &str, n: u64, place: Place) -> Run<QuestionOutcome> {
        let (floor, f) = (Arc::clone(&self.floor), factory.to_owned());
        Box::pin(async move { floor.question(&f, n, place).await })
    }

    /// [`Floor::answer`], or none when it found no place and nothing was sent.
    pub async fn answer(
        &self,
        by: &By,
        factory: &str,
        ask: &AnswerAsk,
    ) -> Option<Result<AnswerOutcome, AnswerFault>> {
        let place = self.places.wait(by, factory, PLACE_WAIT).await.ok()?;
        let answered = self.floor.answer(factory, ask, place).await;
        // A read that began before it may hold the question as it was.
        self.question.forget(&(factory.to_owned(), ask.issue()));
        Some(answered)
    }

    /// The read of `key`: the one that runs, or a new one as soon as `by` has a
    /// place for it. The caller waits no longer than `bound` in all. A factory
    /// is late only where the read had all of it: a caller who first waited for
    /// a place is told [`Unread::Waited`] instead.
    async fn read<K, V>(
        &self,
        runs: &Runs<K, V>,
        key: K,
        (by, factory): (&By, &str),
        bound: Duration,
        start: impl Fn(Place) -> Run<V>,
    ) -> Result<Said<V>, Unread>
    where
        K: Eq + Hash + Clone + Send + 'static,
        V: Clone + Send + Sync + 'static,
    {
        let end = Instant::now() + bound;
        let (mut begun, mut looks) = (false, 0_u32);
        let join = || {
            looks += 1;
            runs.join(&key, || {
                let place = self.places.take(by, Some(factory))?;
                begun = true;
                Ok(start(place))
            })
        };
        let Running { mut told, at } = self.places.wait_for(by, factory, bound, join).await?;
        if begun {
            // Whoever waits for a place to ask the same has it here.
            self.places.look_again();
        }
        let got = match tokio::time::timeout_at(end, told.wait_for(Option::is_some)).await {
            Err(_) if looks > 1 => return Err(Unread::Waited),
            Err(_) => return Err(Unread::Late),
            Ok(Err(_)) => None,
            Ok(Ok(got)) => got.clone(),
        };
        let got = got.unwrap_or_else(|| Err("the read ended with no answer".to_owned()));
        got.map(|got| Said { got, at }).map_err(Unread::Failed)
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
