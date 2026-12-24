//! The workshop's read gate (tehas-app/tehas-industry#2943): a page or a
//! file of a factory follows that factory's repository, the way the Obeya
//! room's check does. A page of a public repository answers without a
//! sign-in at all. A page of a private repository keeps the sign-in gate,
//! and answers only a person who may read the repository. What GitHub
//! cannot tells refuses as well, so a page never answers on a guess. The
//! releases view and its JSON follow their repository too, by the owner's
//! ruling on the open question of the ticket.

use std::collections::{BTreeSet, HashMap};
use std::sync::MutexGuard;

use super::*;
use port_site::{callers, pass};
use tehas_ports::{Actor, Scope};
#[cfg(test)]
use tests::now;
use tokio::sync::watch;
use workshop_auth::Served;
use workshop_sync::obeya::NOT_A_READER;

/// The factories this workshop is on for, as the gate's [`ticket_acts::Env`]
/// sees them: the board's word, never Obeya's, since the pages stand
/// whether or not Obeya is on for a factory (#2943).
struct OnFor(BTreeSet<String>);

impl Served for OnFor {
    fn serves(&self, factory: &str) -> bool {
        self.0.contains(factory)
    }
    fn not_on(&self) -> &'static str {
        NOTHING_HERE
    }
}

/// Whether somebody may read a factory's repository, as [`App::reads`] says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reads {
    Yes,
    No,
    /// It could not be found out about a person.
    Unsure,
    /// The code host takes the person's token no more, and the sign-in that
    /// held it has ended.
    SignedOut,
}

/// How long [`App::reads`] waits for the code host.
const READS_WAIT: Duration = Duration::from_secs(8);
/// How long one question of it may take. Its answer is kept for the next.
const READS_ASKING: Duration = Duration::from_secs(30);

/// Who a question is about, by [`auth::Person::key`] or None for nobody
/// signed in, and the factory.
type About = (Option<String>, String);

/// The questions of [`App::reads`] under way, each with its answer to come.
#[derive(Default)]
pub(super) struct Asking(Mutex<HashMap<About, watch::Receiver<Option<Reads>>>>);

/// One question under way: it leaves [`Asking`] however it ends.
struct Question {
    app: Arc<App>,
    about: About,
}

impl Drop for Question {
    fn drop(&mut self) {
        lock(&self.app.asking.0).remove(&self.about);
    }
}

/// Who the gate reads a repository's facts as: the factory's App, for
/// reading, as every code host read of this line's goes.
const PAGE: Actor = Actor::Ours(Scope::Read);

/// Whether GitHub said `f`'s repository is public, the gate's one word on
/// it (#2943), the same question the 2.1 line asked before its check moved
/// through the roads this line keeps: [`ticket_acts::repo_of`] for a
/// repository the board is on for and can name, [`ticket_acts::site_of`]
/// for the site that reaches GitHub for the factory, and the code host's
/// facts read as the App by the `workshop.page` caller. A missing road is
/// a closed door, never a guess: None answers no page, as the error of a
/// missing road did there. What GitHub said now stands beside the person's
/// standing in the same [`ticket_acts::Kept`], kept for the same [`KEEP`].
fn public_now<'a>(env: &'a ticket_acts::Env<'_>) -> MutexGuard<'a, HashMap<String, (i64, bool)>> {
    env.kept.public.lock().unwrap_or_else(|e| e.into_inner())
}

async fn repo_public(env: &ticket_acts::Env<'_>, f: &str) -> Option<bool> {
    ticket_acts::repo_of(env, f).ok()?;
    let kept = public_now(env).get(f).cloned();
    if let Some((at, public)) = kept
        && env.now - at < ticket_acts::KEEP
    {
        return Some(public);
    }
    let site = ticket_acts::site_of(env, f).ok()?;
    let facts = pass::blocking(&site, callers::WORKSHOP_PAGE, move |h| {
        h.code_host(&PAGE)?.facts()
    })
    .await
    .ok()?;
    public_now(env).insert(f.to_owned(), (env.now, facts.public));
    Some(facts.public)
}

/// The factory whose page or file `parts` is, when the read gate answers
/// it: the one owner of the rule's road, read by the gate's own table and
/// by the door's layer that asks [`App::page_gate`] (#2943). A path that
/// names no factory (the landing page, the whole chat, the usage file of
/// every factory, the room) is no one repository's page: the sign-in's
/// tail keeps it, as it keeps the sign-in's own arms. The machine roads
/// that name a factory hold their own doors before this is asked: the
/// millwright's queue arm, the senders' messages, health and the files the
/// pages load, Obeya's annex routes, and a factory site, which holds no
/// session at all (#816).
pub(super) fn page_factory(site: &Site, parts: &[&str]) -> Option<String> {
    let named = |f: &str| (!f.is_empty()).then(|| f.to_owned());
    match site {
        Site::Industry => match parts {
            ["factory", f] => named(f),
            [
                "factory",
                f,
                "milestones" | "milestones.json" | "releases" | "releases.json" | "usage.json"
                | "live",
            ] => named(f),
            ["f", f, "t", _] => named(f),
            ["chat", f] => named(f),
            ["api", f, "ticket", _, ..] => named(f),
            _ => None,
        },
        Site::Chat => match parts {
            [f, "ticket", _] => named(f),
            ["chat", f] => named(f),
            ["api", f, "ticket", _, ..] => named(f),
            ["api", f, "lines" | "events" | "queue" | "waits"] => named(f),
            _ => None,
        },
        Site::Host(f) => match parts {
            ["ticket", _] | ["api", "ticket", _, ..] => Some(f.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the door's gate may stand aside for this request because the
/// read gate answers it: a GET of a factory's page whose repository this
/// workshop knows (#2943). The gate's table steps aside for what the gate
/// truly answers, and for nothing else: a factory the workshop does not
/// know keeps the tail's sign-in gate, as it always did, so the rule can
/// never open a door the sign-in kept shut.
pub(super) fn answers_get(app: &App, site: &Site, parts: &[&str], method: &Method) -> bool {
    *method == Method::GET
        && page_factory(site, parts)
            .is_some_and(|f| lock(&app.board.known).repos.contains_key(f.as_str()))
}

impl App {
    /// The door's read gate (#2943), asked by the gate's layer once the
    /// gate's own table passed the request: the response when the page of
    /// the factory the path names must not answer, None when it may. A
    /// public repository answers anyone, with no sign-in; a private one
    /// answers a signed-in reader only, refused as Obeya's gate refuses.
    /// A person the door holds no session of keeps the gate's own answer:
    /// the sign-in's page, or the sign-in's answer of a call. The page of
    /// the repository never answers on a guess: with no word from GitHub
    /// the check fails closed, and the page stays shut.
    /// The page of a factory without a chat answers its labellers alone
    /// ([`labellers`]).
    /// The parts it reads are those the door's layer holds before the
    /// first wait, given over as owned values: the gate's future carries
    /// the method, the path and the headers across the call to GitHub,
    /// never the body's handle.
    pub(super) async fn page_gate(
        &self,
        headers: HeaderMap,
        path: String,
        method: Method,
    ) -> Option<Response<Out>> {
        let path = path.as_str();
        let auth = self.auth.get()?;
        let host = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let site = self.site_of(host)?;
        // A factory site holds no session and an annex's view site is
        // answered before the gate: neither is read through this rule, as
        // neither ever passed the gate (#816, #2528).
        if matches!(site, Site::Factory(_) | Site::AnnexView(_)) {
            return None;
        }
        // The dispatcher's 400 of a path that is not plain keeps its
        // place before the rule, as before every exemption.
        if !plain_path(path) {
            return None;
        }
        // Obeya's routes hold their own read gate, at its annex door alone.
        if site == Site::Industry && obeya_door(path) {
            return None;
        }
        // The rule is about reading a page. A press asks its own gate
        // where it is taken, before its body is read (`press_asker`).
        if method != Method::GET {
            return None;
        }
        let f = page_factory(&site, &site::segments(path))?;
        let f = f.as_str();
        let Known {
            repos, factories, ..
        } = lock(&self.board.known).clone();
        let chatless = !repos.contains_key(f);
        if chatless && !factories.contains(f) {
            // The arm itself answers a name it has no factory for.
            return None;
        }
        let here = self.tail_here(auth, &site);
        let cookie = headers.get(header::COOKIE).and_then(|c| c.to_str().ok());
        let Some(person) = here
            .as_deref()
            .and_then(|h| auth.person_at(h, cookie, now()))
        else {
            // Nobody is signed in: public stays public, and only GitHub's
            // own word of a public repository opens a page. With the word
            // of a private one, and with no word at all, the gate's own
            // answer stands as it did before the rule: the sign-in's page,
            // or the sign-in's answer of a call. No page of the repository
            // answers on a guess.
            let on = OnFor(factories);
            let env = self.read_env(&repos, &on);
            return match repo_public(&env, f).await {
                Some(true) => None,
                Some(false) | None => Some(
                    self.gate_tail(auth, &site, path, &headers)
                        .unwrap_or_else(not_found),
                ),
            };
        };
        if chatless {
            return (!self.shows_labeller(f, &person.login))
                .then(|| error(StatusCode::FORBIDDEN, NOT_A_LABELLER));
        }
        self.reads_page(f, &person).await.err().map(|r| *r)
    }

    /// What the gate's questions of the code host are asked with.
    fn read_env<'a>(
        &'a self,
        repos: &'a BTreeMap<String, String>,
        on: &'a OnFor,
    ) -> ticket_acts::Env<'a> {
        ticket_acts::Env {
            kept: &self.obeya_kept,
            store: &self.store,
            repos,
            sites: self.tickets.get().map(|t| &t.sites),
            access: on,
            now: now(),
        }
    }

    /// What the code host says of the right of `person` to `f`'s repository.
    /// One question is asked at a time for each sign-in and factory: whoever
    /// comes meanwhile waits for it and takes how it ended.
    async fn right_of(
        &self,
        env: &ticket_acts::Env<'_>,
        person: &auth::Person,
        f: &str,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        let came = tokio::time::Instant::now();
        let _turn = self.rights.turn(f, person).await;
        if let Some(r) = self.rights.unsure(f, person, came.elapsed()) {
            return Err(r);
        }
        let got = ticket_acts::triage(env, person, f).await;
        self.rights.ended(f, person, got.as_ref().map(|_| ()));
        got
    }

    /// The door of a press on a page of `f`: the person of the live session
    /// `req` carries, who presses from the site itself and may read the
    /// factory's repository, or the answer that refuses them. It is asked
    /// before the body is read and before the page's ticket or milestone is
    /// looked for, so a refusal says nothing of either. One who may not read,
    /// and one GitHub does not tell of, get the answer of the page itself. A
    /// factory whose repository the workshop does not know takes a press of
    /// its labellers, and is none here to everybody else.
    /// Only what `req` says in its head is read, and before the first wait:
    /// the future holds none of the request.
    pub(super) fn press_asker<'a, B>(
        &'a self,
        f: &'a str,
        req: &Request<B>,
    ) -> impl Future<Output = Result<auth::Person, Box<Response<Out>>>> + Send + use<'a, B> {
        let person = self
            .person(req)
            .ok_or_else(|| refuse(StatusCode::UNAUTHORIZED, "sign in first"))
            .and_then(|p| self.check_origin(req).map(|()| p));
        async move {
            let person = person?;
            self.reads_page(f, &person).await?;
            Ok(person)
        }
    }

    /// Whether `person` may read the repository of `f`: the one question a
    /// page and a press ask of somebody signed in. The page answers the
    /// person who may read the repository, and refuses one who may not as
    /// Obeya's gate refuses. The question is the one Obeya's door asks, by
    /// the same call: a person it answers None for may not read, and its
    /// error of what GitHub cannot tell is no page either, fail closed, as
    /// the Obeya gate's. What GitHub said is kept for [`ticket_acts::KEEP`].
    pub(super) async fn reads_page(
        &self,
        f: &str,
        person: &auth::Person,
    ) -> Result<(), Box<Response<Out>>> {
        let (repos, on) = {
            let known = lock(&self.board.known);
            (known.repos.clone(), OnFor(known.factories.clone()))
        };
        if !repos.contains_key(f) {
            return if on.serves(f) && self.shows_labeller(f, &person.login) {
                Ok(())
            } else {
                Err(Box::new(not_found()))
            };
        }
        let env = self.read_env(&repos, &on);
        match self.right_of(&env, person, f).await {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(refuse(StatusCode::FORBIDDEN, NOT_A_READER)),
            Err(r) => {
                if r.signed_out {
                    self.end_asker(person);
                }
                Err(Box::new(replied(
                    r.status,
                    StatusCode::BAD_GATEWAY,
                    &r.body,
                )))
            }
        }
    }

    /// Whether anybody may read `f`'s repository, signed in or not: only on
    /// the code host's own word that it is public, and never for a name the
    /// workshop knows no repository of.
    pub(crate) async fn open_to_anyone(&self, f: &str) -> bool {
        let known = lock(&self.board.known).clone();
        let on = OnFor(known.factories);
        let env = self.read_env(&known.repos, &on);
        repo_public(&env, f).await == Some(true)
    }

    /// Whether `person`, or anybody where it is None, may read `f`'s
    /// repository, for annex `access` or, where that is None, for the
    /// workshop itself. The one answer for whoever asks before it shows or
    /// sends something of a factory.
    ///
    /// Nobody signed in hears `Yes` of a public repository and `No` of
    /// everything else, a name that is no factory among it. A person hears
    /// `No` only where the code host says so, or the annex is not on for `f`;
    /// what cannot be found out in [`READS_WAIT`] is `Unsure`.
    ///
    /// Those who ask the same at once share one question of the code host. It
    /// goes on when none of them waits any more, so a slow answer is there
    /// for the next one.
    pub(crate) async fn reads(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
        f: &str,
        access: Option<&AnnexAccess>,
    ) -> Reads {
        if access.is_some_and(|access| !access.serves(f)) {
            return Reads::No;
        }
        let doubt = person.map_or(Reads::No, |_| Reads::Unsure);
        if !lock(&self.board.known).repos.contains_key(f) {
            return doubt;
        }
        let mut answer = self.asking_of(person, f);
        let said = answer.wait_for(Option::is_some);
        match tokio::time::timeout(READS_WAIT, said).await {
            Ok(Ok(said)) => said.unwrap_or(doubt),
            Ok(Err(_)) | Err(_) => doubt,
        }
    }

    /// The question of the code host about `person` and `f`: the one under
    /// way, or a new one.
    fn asking_of(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
        f: &str,
    ) -> watch::Receiver<Option<Reads>> {
        let about = (person.map(|p| p.key().to_owned()), f.to_owned());
        let mut asking = lock(&self.asking.0);
        if let Some(answer) = asking.get(&about) {
            return answer.clone();
        }
        let (tell, answer) = watch::channel(None);
        asking.insert(about.clone(), answer.clone());
        let question = Question {
            app: Arc::clone(self),
            about,
        };
        let person = person.cloned();
        tokio::spawn(async move {
            let (app, f) = (&question.app, question.about.1.as_str());
            let asked = app.ask_reads(person.as_ref(), f);
            match (tokio::time::timeout(READS_ASKING, asked).await, &person) {
                (Ok(said), _) => {
                    tell.send_replace(Some(said));
                }
                (Err(_), Some(person)) => app.rights.ran_out(f, person),
                (Err(_), None) => {}
            }
        });
        answer
    }

    async fn ask_reads(&self, person: Option<&auth::Person>, f: &str) -> Reads {
        let Some(person) = person else {
            return match self.open_to_anyone(f).await {
                true => Reads::Yes,
                false => Reads::No,
            };
        };
        let known = lock(&self.board.known).clone();
        let on = OnFor(known.factories);
        let env = self.read_env(&known.repos, &on);
        match self.right_of(&env, person, f).await {
            Ok(Some(_)) => Reads::Yes,
            Ok(None) => Reads::No,
            Err(r) if r.signed_out => {
                self.end_asker(person);
                Reads::SignedOut
            }
            Err(_) => Reads::Unsure,
        }
    }

    /// Ends the sign-in of `person`, whose token the code host takes no more,
    /// with all that was made of it. Another one of the same person has a
    /// token of its own, and stays.
    fn end_asker(&self, person: &auth::Person) {
        if person.by_handle() {
            self.people.end_by_key(person.key(), Moment::now());
        } else if let Some(auth) = self.auth.get() {
            auth.end_sign_in(person);
        }
    }

    /// [`App::page_gate`]'s rule for a person who is known already, as a press
    /// whose answer shows a ticket of `f` has it, or a call of the Interface's
    /// program: the refusal of a person who may not read its repository.
    pub(crate) async fn press_gate(&self, person: &auth::Person, f: &str) -> Option<Response<Out>> {
        self.auth.get()?;
        let refused = self.reads_page(f, person).await.err()?;
        Some(as_problem(*refused))
    }

    /// Whether the word kept of `f`'s repository says it is public. Nothing
    /// is asked.
    pub(super) fn known_public(&self, f: &str) -> bool {
        let kept = self.obeya_kept.public.lock();
        let kept = kept.unwrap_or_else(|e| e.into_inner());
        kept.get(f)
            .is_some_and(|(at, public)| *public && now() - at < ticket_acts::KEEP)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};

    use super::*;

    thread_local! {
        /// The time a test set for [`now`], on its own thread.
        static TIME: Cell<Option<i64>> = const { Cell::new(None) };
    }

    /// The gate's clock in this file's tests: the time one set, else the
    /// clock's.
    pub(super) fn now() -> i64 {
        TIME.get().unwrap_or_else(net::now)
    }

    /// An answer is kept five minutes from its question, for a person and for
    /// nobody signed in, and then the code host is asked again.
    #[tokio::test]
    async fn an_answer_is_asked_again_after_five_minutes() {
        for (signed_in, then) in [(true, Reads::Unsure), (false, Reads::No)] {
            let dir = testing::TestDir::new("reader-age");
            let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
            let (notify, _) = broadcast::channel(1);
            let app = App::new(store, notify, Vec::new());
            let (f, repo) = ("acme-web".to_owned(), "acme/web".to_owned());
            app.set_known(Known {
                factories: BTreeSet::from([f.clone()]),
                repos: BTreeMap::from([(f.clone(), repo.clone())]),
                endpoints: Vec::new(),
            });
            let person = auth::Person::new("person-1".into(), "made-up".into());
            let world = World::new().person(person.key(), "person-1");
            // It says the first time and refuses to say the next.
            let once = Faulty::new(FakeSite::new(&world))
                .on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
                .after(1);
            let site: Arc<dyn tehas_ports::Site> = Arc::new(once);
            let setup = TicketSetup {
                factory: f.clone(),
                repo,
                tickets: settings::Tickets::Managed,
                markers: Default::default(),
                machine: Default::default(),
            };
            app.keep_tickets(vec![setup], BTreeMap::from([(f.clone(), site)]));
            let person = signed_in.then_some(&person);

            // Set back, so that a word dated by the machine's clock shows.
            let start = net::now() - 1000;
            TIME.set(Some(start));
            assert_eq!(app.reads(person, &f, None).await, Reads::Yes);
            TIME.set(Some(start + 299));
            assert_eq!(app.reads(person, &f, None).await, Reads::Yes);
            TIME.set(Some(start + 300));
            assert_eq!(app.reads(person, &f, None).await, then);
        }
    }

    /// An annex that is not on for the factory is a no, and nobody is asked.
    /// One that is on is no answer yet.
    #[tokio::test]
    async fn an_annex_that_is_not_on_reads_nothing() {
        let dir = testing::TestDir::new("reader-annex");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(1);
        let app = App::new(store, notify, Vec::new());
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let access = |on: &[&str]| {
            let on: Vec<String> = on.iter().map(|f| (*f).to_owned()).collect();
            AnnexAccess::new("https://annex.example.org".into(), on)
        };
        for (on, said) in [
            (&["acme-api"][..], Reads::No),
            (&["acme-web"], Reads::Unsure),
        ] {
            let got = app
                .reads(Some(&person), "acme-web", Some(&access(on)))
                .await;
            assert_eq!(got, said, "{on:?}");
        }
    }

    /// The workshop of the one factory acme-web, reached through `site`.
    fn shop(d: &testing::TestDir, site: impl tehas_ports::Site + 'static) -> (Arc<App>, Arc<Auth>) {
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let app = App::new(store, broadcast::channel(16).0, Vec::new());
        let auth = Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        }));
        app.sign_in_with(Arc::clone(&auth));
        app.set_known(Known {
            factories: BTreeSet::from(["acme-web".to_owned()]),
            repos: BTreeMap::from([("acme-web".to_owned(), "acme/acme-web".to_owned())]),
            endpoints: Vec::new(),
        });
        app.keep_tickets(
            vec![TicketSetup {
                factory: "acme-web".into(),
                repo: "acme/acme-web".into(),
                tickets: settings::Tickets::Labels,
                markers: Default::default(),
                machine: Default::default(),
            }],
            BTreeMap::from([(
                "acme-web".to_owned(),
                Arc::new(site) as Arc<dyn tehas_ports::Site>,
            )]),
        );
        (app, auth)
    }

    /// What GitHub said of a person counts for [`ticket_acts::KEEP`]: a
    /// right taken away between two messages is heard when that is over, and
    /// not before.
    #[tokio::test]
    async fn a_right_taken_away_counts_when_the_kept_word_is_over() {
        let d = testing::TestDir::new("workshop-press-gate");
        let jules = auth::Person::new("jules".into(), "gho_secret".into());
        let world = World::new().private().person(jules.key(), "jules");
        let facts = Op::CodeHost(CodeHostOp::Facts);
        let site = Faulty::new(FakeSite::new(&world))
            .on(facts, Fault::Forbidden)
            .after(1);
        let (app, auth) = shop(&d, site);
        let id = auth.session_for(jules, now()).unwrap();
        let press = Request::builder()
            .method(Method::POST)
            .header(header::HOST, "industry.tehas")
            .header(header::ORIGIN, "http://industry.tehas")
            .header(header::COOKIE, format!("{}={id}", auth::COOKIE))
            .body(())
            .unwrap();
        let ask = || async {
            let got = app.press_asker("acme-web", &press).await;
            got.map(|p| p.login).map_err(|r| r.status())
        };
        assert_eq!(ask().await, Ok("jules".to_owned()));
        app.obeya_kept.age(ticket_acts::KEEP - 10);
        assert_eq!(ask().await, Ok("jules".to_owned()));
        app.obeya_kept.age(10);
        assert_eq!(ask().await, Err(StatusCode::FORBIDDEN));
    }

    /// The word that a repository is public counts for
    /// [`ticket_acts::KEEP`]: once it is over, a repository made private
    /// shows on the landing page and at its own page to its readers alone.
    #[tokio::test]
    async fn the_word_of_a_public_repository_runs_out() {
        let d = testing::TestDir::new("workshop-public-word");
        let kim = auth::Person::new("kim".into(), "gho_secret".into());
        let me = tehas_ports::Actor::Person(tehas_ports::PersonKey::new(kim.key()));
        let world = World::new().person(kim.key(), "kim");
        // Kim may not read it once it is private.
        let site = Faulty::new(FakeSite::new(&world))
            .on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
            .by(me);
        let (app, auth) = shop(&d, site);
        app.board().set_activity(
            vec![workshop_sync::Act {
                seq: 1,
                at: now(),
                factory: "acme-web".to_owned(),
                issue: 7,
                verb: "file".to_owned(),
                detail: "marmalade".to_owned(),
            }],
            now(),
        );
        let id = auth.session_for(kim.clone(), now()).unwrap();
        let landing = || async {
            let may = app.readable(Some(kim.clone())).await;
            let page = app.landing(None, Some("kim".to_owned()), &may).into_body();
            let page = axum::body::to_bytes(axum::body::Body::new(page), usize::MAX).await;
            String::from_utf8_lossy(&page.unwrap()).contains("marmalade")
        };
        let page = |cookie: Option<String>| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, "industry.tehas".parse().unwrap());
            if let Some(c) = cookie {
                headers.insert(header::COOKIE, c.parse().unwrap());
            }
            app.page_gate(headers, "/factory/acme-web".to_owned(), Method::GET)
        };
        let kims = format!("{}={id}", auth::COOKIE);
        assert!(page(None).await.is_none(), "public answers anyone");
        assert!(landing().await, "public shows to anyone");
        let _ = world.clone().private();
        app.obeya_kept.age(ticket_acts::KEEP - 10);
        assert!(page(None).await.is_none(), "the word still counts");
        assert!(landing().await, "the word still counts");
        app.obeya_kept.age(10);
        assert!(!landing().await, "the landing page after the word");
        assert!(page(None).await.is_some(), "its page after the word");
        let answer = page(Some(kims)).await.map(|r| r.status());
        assert_eq!(answer, Some(StatusCode::FORBIDDEN));
    }
}
