//! The workshop's read gate (tehas-app/tehas-industry#2943): a page or a
//! file of a factory follows that factory's repository, the way the Obeya
//! room's check does. A page of a public repository answers without a
//! sign-in at all. A page of a private repository keeps the sign-in gate,
//! and answers only a person who may read the repository. What GitHub
//! cannot tells refuses as well, so a page never answers on a guess. The
//! releases view and its JSON follow their repository too, by the owner's
//! ruling on the open question of the ticket.
//!
//! A press follows it as well: [`PRESSES`] names every one, and a request
//! that is no read and is not named there reaches nothing.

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

/// A press on a factory at the people's address, a `POST` alone.
pub(super) struct AtDoor {
    site: &'static str,
    /// Its path. The first name in it is the factory's; on a host site the
    /// site is the factory's.
    shape: &'static str,
    /// Whether it names its window, in a header that no other site can send.
    /// Any other says by its `Origin` that it comes from the site itself.
    window: bool,
    /// The most bytes of its body.
    max: usize,
    /// How long its body may take.
    time: Duration,
}

/// Every press on a factory at the people's address. Each is for who may read
/// the factory's repository, which is asked before its body is read and before
/// anything is looked up for it ([`App::page_gate`]), and again once its body
/// is whole ([`App::whole`]), with whether the person is an operator where it
/// is a press in the chat. What more a press needs, it asks itself.
pub(super) const PRESSES: &[AtDoor] = &[
    of(LANDING, "/factory/{f}/milestones"),
    on_a_ticket(LANDING, "/api/{f}/ticket/{n}/act"),
    on_a_ticket(CHAT, "/api/{f}/ticket/{n}/act"),
    on_a_ticket(HOST, "/api/ticket/{n}/act"),
    from_a_window("/api/{f}/say"),
    from_a_window("/api/{f}/waits"),
    from_a_window("/api/{f}/queue"),
    from_a_window("/api/{f}/control"),
];

const LANDING: &str = "landing";
const CHAT: &str = "chat";
const HOST: &str = "host";

const fn of(site: &'static str, shape: &'static str) -> AtDoor {
    AtDoor {
        site,
        shape,
        window: false,
        max: BODY_MAX,
        time: PRESS_TIME,
    }
}

/// How long a text for a logbook may take: the longest, of [`LOG_MAX`]
/// characters at three bytes each, is 180 KB, which is 29 s at 50 kbit/s.
const LOG_TIME: Duration = Duration::from_secs(30);

/// A press on a ticket, which may hold a text for its logbook.
const fn on_a_ticket(site: &'static str, shape: &'static str) -> AtDoor {
    AtDoor {
        max: logbook::ACT_BODY_MAX,
        time: LOG_TIME,
        ..of(site, shape)
    }
}

/// A press in the chat, which is an operator's besides.
const fn from_a_window(shape: &'static str) -> AtDoor {
    AtDoor {
        window: true,
        ..of(CHAT, shape)
    }
}

/// [`PRESSES`], each by its site and its path, for the test that walks them.
pub(super) fn presses() -> impl Iterator<Item = (&'static str, &'static str)> {
    PRESSES.iter().map(|p| (p.site, p.shape))
}

/// The press that `path` is on `site`, and the factory it is on.
pub(super) fn press_at(site: &Site, path: &str) -> Option<(&'static AtDoor, String)> {
    let here = match site {
        Site::Industry => LANDING,
        Site::Chat => CHAT,
        Site::Host(_) => HOST,
        _ => return None,
    };
    PRESSES.iter().find_map(|p| {
        let names = (p.site == here).then(|| landing_binds(path, p.shape))??;
        let f = match site {
            Site::Host(f) => f.as_str(),
            _ => names.first()?,
        };
        Some((p, f.to_owned()))
    })
}

/// What `path` is answered where nothing is, as the dispatcher says it.
fn nothing(path: &str) -> Response<Out> {
    match call_path(path) {
        true => as_problem(not_found()),
        false => not_found(),
    }
}

/// Whether a request that is no read has a door of its own, which asks who
/// may: the sign-in's routes, an annex's, the relay's, and a sender's message,
/// which has a key.
fn own_door(site: &Site, path: &str) -> bool {
    match site {
        _ if path == "/auth" || path.starts_with("/auth/") => true,
        Site::Industry => annex_path(path).is_some() || relay_route(path),
        Site::Chat => landing_binds(path, "/api/{f}/messages").is_some(),
        _ => false,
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
        let mut window = false;
        let f = match method {
            Method::GET => page_factory(&site, &site::segments(path))?,
            _ if own_door(&site, path) => return None,
            // A press shows what a page shows, and works on it: it is for
            // who may read the page. Any other request that is no read is
            // answered here, so that no press is taken that is not named.
            _ => match press_at(&site, path).filter(|_| method == Method::POST) {
                Some((p, f)) => {
                    window = p.window;
                    if !window && let Err(r) = self.check_origin(&headers) {
                        return Some(*r);
                    }
                    f
                }
                None => return Some(nothing(path)),
            },
        };
        let f = f.as_str();
        let here = self.tail_here(auth, &site);
        let cookie = headers.get(header::COOKIE).and_then(|c| c.to_str().ok());
        let person = here
            .as_deref()
            .and_then(|h| auth.person_at(h, cookie, now()));
        // No press is nobody's, whether there is such a factory or not.
        if person.is_none() && method != Method::GET {
            return Some(error(StatusCode::UNAUTHORIZED, "sign in first"));
        }
        let Known {
            repos, factories, ..
        } = lock(&self.board.known).clone();
        if !repos.contains_key(f) {
            if !factories.contains(f) {
                // There is no factory of that name.
                return Some(nothing(path));
            }
            // A factory without a chat: its labellers alone.
            return match person {
                Some(p) if self.shows_labeller(f, &p.login) => None,
                Some(_) if method != Method::GET => Some(nothing(path)),
                Some(_) => Some(error(StatusCode::FORBIDDEN, NOT_A_LABELLER)),
                None => Some(
                    self.gate_tail(auth, &site, path, &headers)
                        .unwrap_or_else(not_found),
                ),
            };
        }
        let on = OnFor(factories);
        let env = self.read_env(&repos, &on);
        let Some(person) = person else {
            // Nobody is signed in: public stays public, and only GitHub's
            // own word of a public repository opens a page. With the word
            // of a private one, and with no word at all, the gate's own
            // answer stands as it did before the rule: the sign-in's page,
            // or the sign-in's answer of a call. No page of the repository
            // answers on a guess. No press is nobody's.
            return match repo_public(&env, f).await {
                Some(true) if method == Method::GET => None,
                _ => Some(
                    self.gate_tail(auth, &site, path, &headers)
                        .unwrap_or_else(not_found),
                ),
            };
        };
        // Signed in: the page answers the person who may read the
        // repository, and refuses one who may not as Obeya's gate refuses.
        // The question is the one Obeya's door asks, by the same call: a
        // person it answers None for may not read, and its error of what
        // GitHub cannot tells is no page either, fail closed, as the
        // Obeya gate's.
        if let Some(refused) = self.reader_only(auth, &env, &person, f).await {
            return Some(refused);
        }
        // A press in the chat is an operator's besides, from one window.
        if window && self.board.tabs.contains_key(f) {
            let may = self.operator_as(f, person);
            let may = may.and_then(|_| Self::viewer(&headers));
            return may.err().map(|r| *r);
        }
        None
    }

    /// `req` as it goes on from the door, once [`App::page_gate`] let it by. A
    /// press goes on with its body whole, and after the same questions again,
    /// so that none of its handlers has a body that was not asked for twice.
    /// Every other request goes on as it came.
    pub(super) async fn whole(&self, req: AxumRequest) -> Result<AxumRequest, Box<Response<Out>>> {
        let Some(press) = self.press_of(&req) else {
            return Ok(req);
        };
        let (parts, body) = req.into_parts();
        let mut sent = Request::new(body);
        *sent.headers_mut() = parts.headers.clone();
        let body = read_body_within(sent, press.max, press.time).await?;
        let path = parts.uri.path().to_owned();
        let again = self.page_gate(parts.headers.clone(), path, parts.method.clone());
        match again.await {
            Some(refused) => Err(Box::new(refused)),
            None => Ok(Request::from_parts(parts, axum::body::Body::from(body))),
        }
    }

    /// The one of [`PRESSES`] that `req` is.
    fn press_of(&self, req: &AxumRequest) -> Option<&'static AtDoor> {
        let path = req.uri().path();
        if self.auth.get().is_none() || req.method() != Method::POST || !plain_path(path) {
            return None;
        }
        let host = req.headers().get(header::HOST)?.to_str().ok()?;
        press_at(&self.site_of(host)?, path).map(|(press, _)| press)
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

    /// Why `person` may not read `f`'s repository, or None when they may.
    async fn reader_only(
        &self,
        auth: &Auth,
        env: &ticket_acts::Env<'_>,
        person: &auth::Person,
        f: &str,
    ) -> Option<Response<Out>> {
        let person = &person.looked_up();
        match self.right_of(env, person, f).await {
            Ok(Some(_)) => None,
            Ok(None) => Some(error(StatusCode::FORBIDDEN, NOT_A_READER)),
            Err(r) => {
                if r.signed_out {
                    self.refused_by_provider(auth, person);
                }
                Some(replied(r.status, StatusCode::BAD_GATEWAY, &r.body))
            }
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
        let person = &person.looked_up();
        match self.right_of(&env, person, f).await {
            Ok(Some(_)) => Reads::Yes,
            Ok(None) => Reads::No,
            Err(r) if r.signed_out => {
                if let Some(auth) = self.auth.get() {
                    self.refused_by_provider(auth, person);
                }
                Reads::SignedOut
            }
            Err(_) => Reads::Unsure,
        }
    }

    /// [`App::page_gate`]'s rule for a person who is known already, as the
    /// calls of the Interface's program have it: the refusal of a person who
    /// may not read `f`'s repository, or of anybody but the labellers where
    /// the workshop knows none. What the code host said of the person is kept for [`KEEP`], so a
    /// press costs no question of its own.
    ///
    /// [`KEEP`]: ticket_acts::KEEP
    pub(crate) async fn press_gate(&self, person: &auth::Person, f: &str) -> Option<Response<Out>> {
        let auth = self.auth.get()?;
        let known = lock(&self.board.known).clone();
        if !known.repos.contains_key(f) {
            let theirs = known.factories.contains(f) && self.shows_labeller(f, &person.login);
            return (!theirs).then(|| error(StatusCode::NOT_FOUND, NOTHING_HERE));
        }
        let on = OnFor(known.factories);
        let env = self.read_env(&known.repos, &on);
        self.reader_only(auth, &env, person, f).await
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

    /// A request that is no read is taken where [`PRESSES`] names it or it has
    /// a door of its own, and nowhere else.
    #[tokio::test]
    async fn a_press_that_is_not_named_is_nothing() {
        let dir = testing::TestDir::new("reader-presses");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(1);
        let app = App::new(store, notify, Vec::new());
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.example.org".into(),
        })));
        for (method, host, path) in [
            (
                Method::POST,
                "industry.example.org",
                "/factory/acme-web/new",
            ),
            (Method::POST, "industry.example.org", "/api/acme-web/say"),
            (
                Method::PUT,
                "industry.example.org",
                "/api/acme-web/ticket/9/act",
            ),
            (Method::POST, "chat.example.org", "/api/acme-web/new"),
            (Method::DELETE, "chat.example.org", "/api/acme-web/say"),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, HeaderValue::from_static(host));
            let got = app.page_gate(headers, path.into(), method.clone()).await;
            let got = got.map(|r| r.status());
            assert_eq!(got, Some(StatusCode::NOT_FOUND), "{method} {host}{path}");
        }
    }

    /// A body whose next byte comes each time its clock ticks, without an end.
    struct Endless(tokio::time::Interval);

    impl Body for Endless {
        type Data = Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, Self::Error>>> {
            let byte = || Some(Ok(hyper::body::Frame::data(Bytes::from_static(b" "))));
            self.0.poll_tick(cx).map(|_| byte())
        }
    }

    fn endless(every: Duration) -> axum::body::Body {
        let start = tokio::time::Instant::now() + every;
        axum::body::Body::new(Endless(tokio::time::interval_at(start, every)))
    }

    /// A session of a factory that nothing is said to.
    struct Still;

    impl workshop_sessions::Sink for Still {
        fn input(&self, _: workshop_sessions::Input) {}
    }

    /// The body of a press that does not end is given up at its time, though
    /// some of it still comes, and its connection ends with it.
    #[tokio::test(start_paused = true)]
    async fn a_press_whose_body_does_not_end_is_let_go() {
        let dir = testing::TestDir::new("reader-bodies");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(1);
        let still: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(store, notify, vec![("acme-web".to_owned(), still)]);
        app.sign_in_with(Arc::new(
            Auth::new(auth::Sites {
                origin: "http://industry.example.org".into(),
            })
            .with_factories(["acme-web".to_owned()])
            .with_host_sites(true),
        ));
        for (site, shape) in presses() {
            let host = match site {
                HOST => format!("acme-web{}.example.org", settings::HOST_LABEL),
                CHAT => "chat.example.org".into(),
                _ => "industry.example.org".into(),
            };
            let path = shape.replace("{f}", "acme-web").replace("{n}", "9");
            let seconds = if shape.ends_with("/act") { 30 } else { 10 };
            for every in [1, 4, 3600] {
                let req = Request::post(&path).header(header::HOST, &host);
                let req = req.body(endless(Duration::from_secs(every))).unwrap();
                let from = tokio::time::Instant::now();
                let late = app.whole(req).await.unwrap_err();
                assert_eq!(from.elapsed().as_secs(), seconds, "{site} {shape}");
                assert_eq!(late.status(), StatusCode::BAD_REQUEST, "{site} {shape}");
                assert_eq!(late.headers()[header::CONNECTION], "close");
            }
        }
    }

    /// Any other body may take longer as long as it goes on.
    #[tokio::test(start_paused = true)]
    async fn a_body_that_goes_on_has_its_time() {
        for (every, seconds) in [(1, 600), (29, 600), (31, 30), (3600, 30)] {
            let req = Request::new(endless(Duration::from_secs(every)));
            let from = tokio::time::Instant::now();
            let late = read_body(req).await.unwrap_err();
            assert_eq!(from.elapsed().as_secs(), seconds, "each {every} s");
            assert_eq!(late.headers()[header::CONNECTION], "close");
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
        auth.session_for(jules.clone(), now()).unwrap();
        let ask = || async {
            let got = app.press_gate(&jules, "acme-web").await;
            got.map_or(Ok(()), |r| Err(r.status()))
        };
        assert_eq!(ask().await, Ok(()));
        app.obeya_kept.age(ticket_acts::KEEP - 10);
        assert_eq!(ask().await, Ok(()));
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
