//! The workshop's read gate (tehas-app/tehas-industry#2943): a page or a
//! file of a factory follows that factory's repository, the way the Obeya
//! room's check does. A page of a public repository answers without a
//! sign-in at all, but for the chat: its page and its calls ask for a
//! sign-in whatever the repository is. A page of a private repository keeps
//! the sign-in gate, and answers only a person who may read the repository,
//! as the chat always does. What GitHub cannot tells refuses as well, so a
//! page never answers on a guess. The releases view and its JSON follow
//! their repository too, by the owner's ruling on the open question of the
//! ticket.
//!
//! A press follows it as well: [`PRESSES`] names every one, and a request
//! that is no read and is not named there reaches nothing.

use std::collections::{BTreeSet, HashMap};

use super::*;
#[cfg(test)]
use tests::now;
use ticket_acts::KEEP;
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

/// A page or a file of a factory.
pub(super) struct FactoryPage {
    pub(super) factory: String,
    /// Whether it needs a signed-in person also where the repository is
    /// public. False: it follows the repository.
    pub(super) signed_in: bool,
}

/// Whether somebody may read a factory's repository, as [`App::reads`] says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reads {
    Yes,
    No,
    /// It could not be found out about a person.
    Unsure,
    /// There is no factory of this name. Only a person hears it.
    NoFactory,
    /// It cannot be found out, and asking again tells no more: the code host
    /// refuses the question, or nothing reaches it. [`App::reads`] says
    /// `Unsure` of it, and [`App::shut`] why.
    Shut,
    /// The code host takes the person's token no more, and the sign-in that
    /// held it has ended.
    SignedOut,
}

/// How long [`App::reads`] waits for the code host.
const READS_WAIT: Duration = Duration::from_secs(8);
/// How long one question of it may take. Its answer is kept for the next.
pub(super) const READS_ASKING: Duration = Duration::from_secs(30);

/// Who a question is about, by [`auth::Person::key`], and the factory.
type About = (String, String);

/// Marks the refusal of a page of which nobody could find out who may read it:
/// it says nothing of the person. It stays in the server.
#[derive(Clone, Copy)]
struct InDoubt;

pub(super) fn is_doubt(r: &Response<Out>) -> bool {
    r.extensions().get::<InDoubt>().is_some()
}

/// `r` as the refusal of who is not known to read, or not to read.
pub(super) fn in_doubt(mut r: Response<Out>) -> Response<Out> {
    r.extensions_mut().insert(InDoubt);
    r
}

/// What a question stands for that got no yes and no no, by the status of its
/// answer. The code host lets the person ask for nothing there, the repository
/// has no name, or nothing reaches it: asking again tells no more.
fn doubt_of(status: u16) -> Reads {
    match status {
        403 | 404 | 503 => Reads::Shut,
        _ => Reads::Unsure,
    }
}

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

/// The factory whose page or file `parts` is, when the read gate answers
/// it, and whether it is the chat's, which needs a sign-in: the one owner
/// of the rule's road, read by the gate's own table, by the door's layer
/// that asks [`App::page_gate`] (#2943) and by the streams that go on
/// ([`App::held`]). A path that names no factory (the landing page, the
/// whole chat, the usage file of every factory, the room) is no one
/// repository's page: the sign-in's tail keeps it, as it keeps the
/// sign-in's own arms. The machine roads that name a factory hold their own
/// doors before this is asked: the millwright's queue arm, the senders'
/// messages, health and the files the pages load, Obeya's annex routes, and
/// a factory site, which holds no session at all (#816).
pub(super) fn page_factory(site: &Site, parts: &[&str]) -> Option<FactoryPage> {
    let named = |f: &str| {
        (!f.is_empty()).then(|| FactoryPage {
            factory: f.to_owned(),
            signed_in: needs_a_sign_in(site, parts),
        })
    };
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
            ["ticket", _] | ["api", "ticket", _, ..] => named(f),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the page or file of a factory at `parts` is the chat's, which
/// needs a sign-in also where the repository is public. On the chat's own
/// site that is every address but a ticket's, so one added there needs it
/// too.
fn needs_a_sign_in(site: &Site, parts: &[&str]) -> bool {
    match site {
        Site::Chat => !matches!(parts, [_, "ticket", _] | ["api", _, "ticket", _, ..]),
        _ => matches!(parts, ["chat", ..]),
    }
}

/// Whether what is at `parts`, of a factory, is for a person alone: its chat, and
/// each call of a page for a person's own view, as a ticket's data. Whatever else
/// follows the repository anybody reads of a public one.
fn for_a_person(parts: &[&str]) -> bool {
    matches!(parts, ["chat" | "api", ..])
}

/// The factory a view opened as a page is told by its `factory` query, read
/// as that page reads it ([`App::view_page`]).
fn view_factory(site: &Site, parts: &[&str], query: &str) -> Option<String> {
    match (site, parts) {
        (Site::Industry, ["v", _, _]) => param(query, "factory").map(str::to_owned),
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
pub(super) const LOG_TIME: Duration = Duration::from_secs(30);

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
            .is_some_and(|p| lock(&app.board.known).repos.contains_key(&p.factory))
}

impl App {
    /// Whether `page` answers somebody not signed in: one that follows its
    /// repository, by [`App::open_to_anyone`].
    pub(super) fn answers_anyone(&self, page: &FactoryPage) -> bool {
        !page.signed_in && self.open_to_anyone(&page.factory)
    }

    /// The door's read gate (#2943), asked by the gate's layer once the
    /// gate's own table passed the request: the response when the page of
    /// the factory the path names must not answer, None when it may. A
    /// public repository answers anyone, with no sign-in; a private one,
    /// and the chat of either, answers a signed-in reader only, refused as
    /// Obeya's gate refuses.
    /// A person the door holds no session of keeps the gate's own answer:
    /// the sign-in's page, or the sign-in's answer of a call. The page of
    /// the repository never answers on a guess: with no word from GitHub
    /// the check fails closed, and the page stays shut. Only a signed-in
    /// person's request asks GitHub; the word of a public repository is
    /// read ahead ([`public_word`]).
    /// The page of a view follows the factory it is told, as that factory's
    /// own page does.
    /// The page of a factory without a chat answers its labellers alone
    /// ([`labellers`]).
    /// The parts it reads are those the door's layer holds before the
    /// first wait, given over as owned values: the gate's future carries
    /// the method, the path and the headers across the call to GitHub,
    /// never the body's handle.
    pub(super) async fn page_gate(
        self: &Arc<Self>,
        headers: HeaderMap,
        path: String,
        query: String,
        method: Method,
        from: caller::CameFrom,
    ) -> Option<Response<Out>> {
        let path = path.as_str();
        let auth = self.auth.get()?;
        let host = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let site = self.site_of(host, from)?;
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
        let parts = site::segments(path);
        let view = view_factory(&site, &parts, &query).filter(|_| method == Method::GET);
        // A press is a person's whatever its page is, which is asked below.
        let follows = |factory| FactoryPage {
            factory,
            signed_in: false,
        };
        let page = match method {
            Method::GET => page_factory(&site, &parts).or_else(|| view.clone().map(follows))?,
            _ if own_door(&site, path) => return None,
            // A press shows what a page shows, and works on it: it is for
            // who may read the page. Any other request that is no read is
            // answered here, so that no press is taken that is not named.
            _ => match press_at(&site, path).filter(|_| method == Method::POST) {
                Some((p, f)) => {
                    window = p.window;
                    if !window && let Err(r) = self.check_origin(&headers, from) {
                        return Some(*r);
                    }
                    follows(f)
                }
                None => return Some(nothing(path)),
            },
        };
        let f = page.factory.as_str();
        let here = self.tail_here(auth, &site);
        let cookie = cookies(&headers);
        let person = here
            .as_deref()
            .and_then(|h| auth.person_at(h, cookie.as_deref(), now()));
        // No press is nobody's, whether there is such a factory or not.
        if person.is_none() && method != Method::GET {
            return Some(error(StatusCode::UNAUTHORIZED, "sign in first"));
        }
        if let Some(person) = person.as_ref().filter(|_| method != Method::GET) {
            if let Some(refused) = self.press_gate(person, f).await {
                return Some(match refused.status() {
                    StatusCode::NOT_FOUND => nothing(path),
                    _ => refused,
                });
            }
            // A press in the chat is an operator's besides, from one window.
            if window && self.board.tabs.contains_key(f) {
                let may = self.operator_as(f, person.clone());
                let may = may.and_then(|_| Self::viewer(&headers));
                return may.err().map(|r| *r);
            }
            return None;
        }
        // Who somebody is comes before the name, so that the answer without a
        // sign-in does not say whether there is a factory of that name.
        let Some(person) = person else {
            // Nobody is signed in: public stays public, the chat aside, and
            // only the kept word of a public repository opens a page, as it
            // stands: this answer waits for nothing. For the chat, with the
            // word of a private one, and with no word at all, the gate's own
            // answer stands as it did before the rule: the sign-in's page, or
            // the sign-in's answer of a call. No page of the repository
            // answers on a guess.
            if self.answers_anyone(&page) {
                return None;
            }
            let refused = self.gate_tail(auth, &site, path, &headers, from.0);
            return Some(refused.unwrap_or_else(not_found));
        };
        let Known {
            repos, factories, ..
        } = lock(&self.board.known).clone();
        if !repos.contains_key(f) {
            if view.is_some() {
                // The arm itself answers a view of a factory without a chat,
                // which has none, and of a name that is no factory's.
                return None;
            }
            if !factories.contains(f) {
                // There is no factory of that name.
                return Some(nothing(path));
            }
            // A factory without a chat: its labellers alone.
            if self.shows_labeller(f, &person.login) {
                return None;
            }
            return Some(error(StatusCode::FORBIDDEN, NOT_A_LABELLER));
        }
        let read = match parts.last() {
            // A page whose stream is refused asks for it again by itself.
            Some(&("events" | "live")) => self.right_shared(&person, f).await,
            _ => self.right_to(&person, f).await,
        };
        let ended = read.as_ref().is_err_and(|r| r.signed_out);
        let refused = Self::shown(read).err()?;
        // What anybody reads this person reads too, whatever the code host says
        // of them.
        let opens = !ended && !for_a_person(&parts) && self.answers_anyone(&page);
        (!opens).then_some(*refused)
    }

    /// `req` as it goes on from the door, once [`App::page_gate`] let it by. A
    /// press goes on with its body whole, and after the same questions again,
    /// so that none of its handlers has a body that was not asked for twice.
    /// Every other request goes on as it came.
    pub(super) async fn whole(
        self: &Arc<Self>,
        req: AxumRequest,
    ) -> Result<AxumRequest, Box<Response<Out>>> {
        let Some(press) = self.press_of(&req) else {
            return Ok(req);
        };
        let (parts, body) = req.into_parts();
        let mut sent = Request::new(body);
        *sent.headers_mut() = parts.headers.clone();
        let body = read_body_within(sent, press.max, press.time).await?;
        let path = parts.uri.path().to_owned();
        let query = parts.uri.query().unwrap_or("").to_owned();
        let from = caller::came(&parts.extensions);
        let again = self.page_gate(
            parts.headers.clone(),
            path,
            query,
            parts.method.clone(),
            from,
        );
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
        press_at(&self.site_of(host, caller::came(req.extensions()))?, path).map(|(press, _)| press)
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
            board: &self.board,
            sites: self.tickets.get().map(|t| &t.sites),
            access: on,
            now: now(),
        }
    }

    /// What a person is told where the code host said `read` of them: nothing
    /// where they may read. A page refuses one who may not as Obeya's gate
    /// refuses. The question is the one Obeya's door asks, by the same call: a
    /// person it answers None for may not read, and its error of what GitHub
    /// cannot tell is no page either, fail closed, as the Obeya gate's. A
    /// refused sign-in was ended by [`App::right_to`], which knows when it asked.
    pub(super) fn shown(
        read: Result<Option<bool>, ticket_acts::Reply>,
    ) -> Result<(), Box<Response<Out>>> {
        match read {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(refuse(StatusCode::FORBIDDEN, NOT_A_READER)),
            Err(r) => {
                let refused = replied(r.status, StatusCode::BAD_GATEWAY, &r.body);
                Err(Box::new(match r.signed_out {
                    true => refused,
                    false => in_doubt(refused),
                }))
            }
        }
    }

    /// What the code host says of `person` and the repository of `f`, as
    /// [`ticket_acts::triage`] keeps it for [`ticket_acts::KEEP`]: None when
    /// they may not read it. One question is asked at a time for each sign-in
    /// and factory: whoever comes meanwhile waits for it and takes how it
    /// ended. One without an answer after [`READS_ASKING`] is a doubt.
    ///
    /// Who leaves gives up their place in the line. A question that is under way
    /// goes on, and its answer is there for who asks next.
    pub(super) async fn right_to(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        // Not in line behind who asks again before the kept word ends.
        let known = lock(&self.board.known).clone();
        let on = OnFor(known.factories);
        match ticket_acts::kept_triage(&self.read_env(&known.repos, &on), person, f) {
            Some(kept) => Ok(kept),
            None => self.right_asked(person, f, KEEP).await,
        }
    }

    /// [`App::right_within`], with an end: a question without an answer after
    /// [`READS_ASKING`] is a doubt.
    pub(super) async fn right_asked(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        let asked = self.right_within(person, f, old);
        let said = tokio::time::timeout(READS_ASKING, asked).await;
        said.unwrap_or_else(|_| Err(self.rights.ran_out(f, person)))
    }

    /// [`App::right_to`], by a word that is not `old` seconds old yet, or else
    /// asked now, in a task of its own that has the turn until it ends, after
    /// [`READS_ASKING`] at the latest.
    async fn right_within(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        let came = tokio::time::Instant::now();
        let turn = self.rights.turn(f, person).await;
        if let Some(r) = self.rights.unsure(f, person, came.elapsed()) {
            return Err(r);
        }
        let (app, person, f) = (Arc::clone(self), person.clone(), f.to_owned());
        let question = tokio::spawn(async move {
            let _turn = turn;
            let said = tokio::time::timeout(READS_ASKING, app.right_now(&person, &f, old)).await;
            said.unwrap_or_else(|_| Err(app.rights.ran_out(&f, &person)))
        });
        question.await.expect("the question runs to its end")
    }

    /// The question of [`App::right_within`], for who has the turn.
    async fn right_now(
        &self,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> Result<Option<bool>, ticket_acts::Reply> {
        let known = lock(&self.board.known).clone();
        let on = OnFor(known.factories);
        let env = self.read_env(&known.repos, &on);
        let person = &person.looked_up();
        let began = tokio::time::Instant::now();
        let got = ticket_acts::triage_within(&env, person, f, old).await;
        // Ended here, by whom this question was asked for, before any who
        // share its answer have it: they came later, as other sign-ins may.
        if let Err(r) = &got
            && r.signed_out
            && let Some(auth) = self.auth.get()
        {
            self.refused_by_provider(auth, person);
        }
        let ended = got.as_ref().map(|_| ());
        self.rights.ended(f, person, began.elapsed(), ended);
        got
    }

    /// Whether `person`, or anybody where it is None, may read `f`'s
    /// repository, for annex `access` or, where that is None, for the
    /// workshop itself. The one answer for whoever asks before it shows or
    /// sends something of a factory.
    ///
    /// Nobody signed in hears `Yes` of a public repository and `No` of
    /// everything else, a name that is no factory among it. That `Yes` is of the
    /// pages that follow the repository. Its chat is none of them
    /// ([`needs_a_sign_in`]): whoever answers a chat asks for a person first, as
    /// `Inside::reader` does. A person hears
    /// `No` only where the code host says so, or the annex is not on for `f`,
    /// and `NoFactory` of a name that is none; what cannot be found out in
    /// [`READS_WAIT`] is `Unsure`, and so is everything while the workshop has
    /// not read which factories there are.
    ///
    /// Those who ask the same at once share one question of the code host. It
    /// goes on when none of them waits any more, so a slow answer is there
    /// for the next one. One that got no word is asked again after
    /// [`readable::UNSURE`].
    ///
    /// For the workshop itself a person hears `Yes` of a public repository
    /// whatever the code host says of them, as nobody signed in does. That `Yes`
    /// is of the same pages: the chat, a ticket and every press ask for the
    /// person's own right ([`App::press_gate`]).
    pub(crate) async fn reads(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
        f: &str,
        access: Option<&AnnexAccess>,
    ) -> Reads {
        match self.own_right(person, f, access).await {
            Reads::No | Reads::Unsure if access.is_none() && self.open_to_anyone(f) => Reads::Yes,
            own => own,
        }
    }

    /// [`App::reads`] by the code host's word on the person alone.
    pub(super) async fn own_right(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
        f: &str,
        access: Option<&AnnexAccess>,
    ) -> Reads {
        if access.is_some_and(|access| !access.serves(f)) {
            return Reads::No;
        }
        let Some(person) = person else {
            return match self.open_to_anyone(f) {
                true => Reads::Yes,
                false => Reads::No,
            };
        };
        {
            let known = lock(&self.board.known);
            if !known.factories.contains(f) {
                return match known.factories.is_empty() {
                    true => Reads::Unsure,
                    false => Reads::NoFactory,
                };
            }
            if !known.repos.contains_key(f) {
                // One without a chat answers its labellers.
                return match self.shows_labeller(f, &person.login) {
                    true => Reads::Yes,
                    false => Reads::No,
                };
            }
        }
        if let Some((_, may)) = self.word(person, f) {
            return if may { Reads::Yes } else { Reads::No };
        }
        let mut answer = self.asking_of(person, f, KEEP);
        let said = answer.wait_for(Option::is_some);
        match tokio::time::timeout(READS_WAIT, said).await {
            Ok(Ok(said)) => said.filter(|r| *r != Reads::Shut).unwrap_or(Reads::Unsure),
            Ok(Err(_)) | Err(_) => Reads::Unsure,
        }
    }

    /// The question of the code host about `person` and `f`: the one under
    /// way, the last one where it got no word a moment ago or its word is not
    /// `old` seconds old yet, or a new one.
    pub(super) fn asking_of(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
        old: i64,
    ) -> watch::Receiver<Option<Reads>> {
        if let Some((at, may)) = self.word(person, f)
            && ticket_acts::within(at, now(), old)
        {
            return watch::channel(Some(if may { Reads::Yes } else { Reads::No })).1;
        }
        if let Some(r) = self.rights.unsure(f, person, readable::UNSURE) {
            return watch::channel(Some(doubt_of(r.status))).1;
        }
        let about = (person.key().to_owned(), f.to_owned());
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
        let person = person.clone();
        tokio::spawn(async move {
            let (app, f) = (&question.app, question.about.1.as_str());
            let asked = app.right_within(&person, f, old);
            let said = match tokio::time::timeout(READS_ASKING, asked).await {
                Ok(Ok(Some(_))) => Reads::Yes,
                Ok(Ok(None)) => Reads::No,
                Ok(Err(r)) if r.signed_out => Reads::SignedOut,
                Ok(Err(r)) => doubt_of(r.status),
                Err(_) => {
                    app.rights.ran_out(f, &person);
                    Reads::Unsure
                }
            };
            tell.send_replace(Some(said));
        });
        answer
    }

    /// The refusal of `f`'s page where the last question about `person` told
    /// that asking again does not help ([`Reads::Shut`]).
    pub(super) fn shut_page(&self, person: &auth::Person, f: &str) -> Option<Response<Out>> {
        let last = self.rights.unsure(f, person, readable::UNSURE)?;
        if doubt_of(last.status) != Reads::Shut {
            return None;
        }
        Self::shown(Err(last)).err().map(|r| *r)
    }

    /// What a read of `f` on the program's socket is refused with where `f` has
    /// no chat and `person` is not on its list: the word of its page
    /// ([`App::page_gate`]).
    pub(crate) fn not_a_labeller(&self, person: &auth::Person, f: &str) -> Option<Response<Out>> {
        let chatless = {
            let known = lock(&self.board.known);
            known.factories.contains(f) && !known.repos.contains_key(f)
        };
        (chatless && !self.shows_labeller(f, &person.login))
            .then(|| error(StatusCode::FORBIDDEN, NOT_A_LABELLER))
    }

    /// [`App::page_gate`]'s rule for a person who is known already, as the
    /// reads of the Interface's program have it, and a press under
    /// [`App::press_gate`]: the refusal of a person who may not read `f`'s
    /// repository, or of anybody but the labellers where the workshop knows none.
    /// What the code host said of the person is kept for [`KEEP`], so a press costs
    /// no question of its own.
    pub(super) async fn read_gate(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
    ) -> Option<Response<Out>> {
        self.auth.get()?;
        let known = lock(&self.board.known).clone();
        if !known.repos.contains_key(f) {
            let theirs = known.factories.contains(f) && self.shows_labeller(f, &person.login);
            return (!theirs).then(|| error(StatusCode::NOT_FOUND, NOTHING_HERE));
        }
        let read = self.right_to(person, f).await;
        Self::shown(read).err().map(|r| *r)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::Cell;

    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Gate, Op, World};

    use super::*;

    thread_local! {
        /// The time a test set for [`now`], on its own thread.
        static TIME: Cell<Option<i64>> = const { Cell::new(None) };
    }

    /// From now on in this test the time is `at`, for [`now`] alone.
    pub(in crate::web) fn set_now(at: i64) {
        TIME.set(Some(at));
    }

    /// The gate's clock in this file's tests: the time one set, else the
    /// clock's.
    pub(in crate::web) fn now() -> i64 {
        TIME.get().unwrap_or_else(net::now)
    }

    /// An answer about a person is kept five minutes from its question, and
    /// then the code host is asked again.
    #[tokio::test]
    async fn an_answer_is_asked_again_after_five_minutes() {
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
        // It says two times and refuses to say the next.
        let once = Faulty::new(FakeSite::new(&world))
            .on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
            .after(2);
        let site: Arc<dyn tehas_ports::Site> = Arc::new(once);
        let setup = TicketSetup {
            factory: f.clone(),
            repo,
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        };
        app.keep_tickets(vec![setup], BTreeMap::from([(f.clone(), site)]));
        let person = Some(&person);

        // A word is as old as its question: this one's is over already.
        TIME.set(Some(net::now() - 1000));
        assert_eq!(app.reads(person, &f, None).await, Reads::Yes);
        TIME.set(None);
        assert_eq!(app.reads(person, &f, None).await, Reads::Yes);
        app.obeya_kept.age(ticket_acts::KEEP - 10);
        assert_eq!(app.reads(person, &f, None).await, Reads::Yes);
        app.obeya_kept.age(10);
        assert_eq!(app.reads(person, &f, None).await, Reads::Unsure);
    }

    /// Opens with the end of the test, also of one that fails: the runtime
    /// waits for the call the gate holds.
    struct Opened(Gate);
    impl Drop for Opened {
        fn drop(&mut self) {
            self.0.open();
        }
    }

    /// A question that has no answer in its time is kept as one that ended
    /// so, for the lists to go by, and nobody asks it again at once.
    #[tokio::test(start_paused = true)]
    async fn a_question_without_an_answer_is_kept_as_not_known() {
        let dir = testing::TestDir::new("reader-late");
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
        let gate = Opened(Gate::new());
        let held = gate.0;
        let site: Arc<dyn tehas_ports::Site> = Arc::new(
            Faulty::new(FakeSite::new(&world))
                .on(Op::CodeHost(CodeHostOp::Facts), Fault::Held(held)),
        );
        let setup = TicketSetup {
            factory: f.clone(),
            repo,
            tickets: settings::Tickets::Managed,
            markers: Default::default(),
            machine: Default::default(),
        };
        app.keep_tickets(vec![setup], BTreeMap::from([(f.clone(), site)]));
        let kept = |app: &App| {
            app.rights
                .unsure(&f, &person, READS_ASKING)
                .map(|r| r.status)
        };

        let asks = tokio::spawn({
            let (app, person, f) = (Arc::clone(&app), person.clone(), f.clone());
            async move { app.reads(Some(&person), &f, None).await }
        });
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        tokio::time::advance(READS_WAIT).await;
        assert_eq!(asks.await.unwrap(), Reads::Unsure);
        assert_eq!(kept(&app), None, "it is still being asked");
        tokio::time::advance(READS_ASKING - READS_WAIT).await;
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
        assert_eq!(kept(&app), Some(504));
    }

    /// A question of a gate that has no answer in its time lets nobody by. It is
    /// a doubt, and says nothing of the person.
    #[tokio::test(start_paused = true)]
    async fn a_question_out_of_time_is_a_doubt() {
        let d = testing::TestDir::new("reader-out-of-time");
        let jules = auth::Person::new("jules".into(), "made-up".into());
        let world = World::new().person(jules.key(), "jules");
        let gate = Opened(Gate::new());
        let held = gate.0;
        let site = Faulty::new(FakeSite::new(&world))
            .on(Op::CodeHost(CodeHostOp::Facts), Fault::Held(held));
        let (app, _) = shop(&d, site);
        let asks = tokio::spawn({
            let (app, jules) = (Arc::clone(&app), jules.clone());
            async move { app.read_gate(&jules, "acme-web").await }
        });
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        tokio::time::advance(READS_ASKING).await;
        let refused = asks.await.unwrap().expect("nobody is let by");
        assert_eq!(refused.status(), StatusCode::GATEWAY_TIMEOUT);
        assert!(is_doubt(&refused));
    }

    /// A workshop with one factory, a person the code host knows in two
    /// sign-ins, and the site whose questions about them wait for the gate.
    fn slow_factory(
        d: &testing::TestDir,
    ) -> (Arc<App>, [auth::Person; 2], Faulty<FakeSite>, Opened) {
        let gate = Gate::new();
        let again = auth::Person::new("person-1".into(), "made-up-too".into());
        let site = OnceLock::new();
        let (app, person) = one_factory(d, |world| {
            let world = world.clone().person(again.key(), "person-1");
            let held = Fault::Held(gate);
            let slow = Faulty::new(FakeSite::new(&world));
            let slow = slow.on(Op::CodeHost(CodeHostOp::Facts), held);
            site.get_or_init(|| slow).clone()
        });
        let site = site.into_inner().unwrap();
        (app, [person, again], site, Opened(gate))
    }

    /// Asks for `person` whether they may read `f`, and leaves.
    async fn asks_and_leaves(app: &Arc<App>, person: &auth::Person, f: &str) {
        let (app, person, f) = (Arc::clone(app), person.clone(), f.to_owned());
        let asks = tokio::spawn(async move { app.press_gate(&person, &f).await });
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        asks.abort();
        let _ = asks.await;
    }

    /// However often somebody asks and leaves, one question of each sign-in and
    /// factory goes on without them. For a name that is no factory there is none.
    #[tokio::test]
    async fn who_asks_and_leaves_leaves_one_question_running() {
        let d = testing::TestDir::new("reader-leaves");
        let (app, sign_ins, site, _gate) = slow_factory(&d);
        let asked = || site.calls(Op::CodeHost(CodeHostOp::Facts));
        let running = || {
            tokio::runtime::Handle::current()
                .metrics()
                .num_alive_tasks()
        };
        for (n, person) in (1..).zip(&sign_ins) {
            for _ in 0..50 {
                asks_and_leaves(&app, person, "acme-web").await;
                asks_and_leaves(&app, person, "no-such").await;
            }
            let began = std::time::Instant::now();
            while asked() < n {
                assert!(began.elapsed() < Duration::from_secs(10), "not asked");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            assert_eq!((asked(), running()), (n, n as usize), "sign-in {n}");
        }
    }

    /// A question that goes on alone ends in its time, and the next one has its
    /// turn.
    #[tokio::test(start_paused = true)]
    async fn a_question_left_alone_ends_in_its_time() {
        let d = testing::TestDir::new("reader-alone");
        let (app, [person, _], _, gate) = slow_factory(&d);
        let running = || {
            tokio::runtime::Handle::current()
                .metrics()
                .num_alive_tasks()
        };
        asks_and_leaves(&app, &person, "acme-web").await;
        let held = gate.0;
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        tokio::time::advance(READS_ASKING - Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(running(), 1, "before its end");
        tokio::time::advance(Duration::from_millis(2)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        assert_eq!(running(), 0, "after its end");
        let turn = app.rights.turn("acme-web", &person);
        let turn = tokio::time::timeout(Duration::ZERO, turn).await;
        assert!(turn.is_ok(), "its turn is still taken");
    }

    /// A question that its own time ends is a doubt, for who asked it and for
    /// who waits behind them: no yes, no no, and no second question.
    #[tokio::test(start_paused = true)]
    async fn a_question_that_its_time_ends_is_a_doubt() {
        let d = testing::TestDir::new("reader-ran-out");
        let (app, [person, _], site, gate) = slow_factory(&d);
        let asks = || {
            let (app, person) = (Arc::clone(&app), person.clone());
            tokio::spawn(async move { app.right_within(&person, "acme-web", KEEP).await })
        };
        let first = asks();
        let held = gate.0;
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        let sooner = Duration::from_secs(10);
        tokio::time::advance(sooner).await;
        let behind = asks();
        tokio::task::yield_now().await;
        tokio::time::advance(READS_ASKING - sooner + Duration::from_millis(1)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        for (who, asked) in [("first", first), ("behind", behind)] {
            assert!(asked.is_finished(), "{who} still waits");
            let said = asked.await.unwrap();
            let said = said.map_err(|r| (r.status, r.signed_out));
            assert_eq!(said, Err((504, false)), "{who}");
        }
        assert_eq!(site.calls(Op::CodeHost(CodeHostOp::Facts)), 1);
        assert_eq!(app.word(&person, "acme-web"), None);
    }

    /// An answer that was long in coming counts from the moment of its question.
    #[tokio::test]
    async fn a_late_answer_is_as_old_as_its_question() {
        let d = testing::TestDir::new("reader-late-answer");
        let (app, [person, _], _, gate) = slow_factory(&d);
        let start = net::now() - 100;
        TIME.set(Some(start));
        asks_and_leaves(&app, &person, "acme-web").await;
        let held = gate.0;
        tokio::task::spawn_blocking(move || held.arrived())
            .await
            .unwrap();
        TIME.set(Some(start + 25));
        gate.0.open();
        assert_eq!(app.reads(Some(&person), "acme-web", None).await, Reads::Yes);
        assert_eq!(app.word(&person, "acme-web"), Some((start, true)));
    }

    /// Calls at once of one person wait for one question of the code host, and
    /// another person's call waits for a question about them.
    #[tokio::test]
    async fn a_question_under_way_is_one_for_each_person() {
        let d = testing::TestDir::new("reader-each");
        let site = OnceLock::new();
        let (app, person) = one_factory(&d, |world| {
            let counts = site.get_or_init(|| Faulty::new(FakeSite::new(world)));
            counts.clone()
        });
        // The site knows the first person alone.
        let other = auth::Person::new("person-2".into(), "made-up-too".into());
        let reads = |person| app.reads(Some(person), "acme-web", None);
        let (one, same, another) = tokio::join!(reads(&person), reads(&person), reads(&other));
        assert_eq!([one, same], [Reads::Yes, Reads::Yes]);
        assert_eq!(another, Reads::SignedOut);
        let asked = site.get().unwrap().calls(Op::CodeHost(CodeHostOp::Facts));
        assert_eq!(asked, 1, "of the two calls of one person");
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
            let got = app
                .page_gate(
                    headers,
                    path.into(),
                    String::new(),
                    method.clone(),
                    caller::CameFrom::default(),
                )
                .await;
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
                super::HOST => format!("acme-web{}.example.org", settings::HOST_LABEL),
                super::CHAT => "chat.example.org".into(),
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
    pub(in crate::web) fn shop(
        d: &testing::TestDir,
        site: impl tehas_ports::Site + 'static,
    ) -> (Arc<App>, Arc<Auth>) {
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
            let got = app.read_gate(&jules, "acme-web").await;
            got.map_or(Ok(()), |r| Err(r.status()))
        };
        assert_eq!(ask().await, Ok(()));
        app.obeya_kept.age(ticket_acts::KEEP - 10);
        assert_eq!(ask().await, Ok(()));
        app.obeya_kept.age(10);
        assert_eq!(ask().await, Err(StatusCode::FORBIDDEN));
    }

    /// The word that a repository is public, read ahead, counts for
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
                issue: 7117,
                verb: "file".to_owned(),
                detail: "marmalade".to_owned(),
            }],
            now(),
        );
        let id = auth.session_for(kim.clone(), now()).unwrap();
        let landing = || async {
            let seen = app.seen_here(Some(&kim)).await.unwrap();
            let page = landing(&seen, None).into_body();
            let page = axum::body::to_bytes(axum::body::Body::new(page), usize::MAX).await;
            String::from_utf8_lossy(&page.unwrap()).contains("7117")
        };
        let asked = |host: &str, path: &str, cookie: Option<String>| {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, host.parse().unwrap());
            if let Some(c) = cookie {
                headers.insert(header::COOKIE, c.parse().unwrap());
            }
            app.page_gate(
                headers,
                path.to_owned(),
                String::new(),
                Method::GET,
                caller::CameFrom::default(),
            )
        };
        let page = |cookie| asked("industry.tehas", "/factory/acme-web", cookie);
        let chat = |cookie| asked("chat.tehas", "/api/acme-web/lines", cookie);
        let kims = format!("{}={id}", auth::COOKIE);
        app.read_public_words(&app.tickets.get().unwrap().sites)
            .await;
        assert_eq!(app.reads(None, "acme-web", None).await, Reads::Yes);
        assert!(page(None).await.is_none(), "a public page answers anyone");
        let refused = chat(None).await.map(|r| r.status());
        assert_eq!(refused, Some(StatusCode::UNAUTHORIZED), "a chat is no page");
        assert!(landing().await, "public shows to anyone");
        let _ = world.clone().private();
        app.public_words.age(ticket_acts::KEEP - 10);
        assert!(page(None).await.is_none(), "the word still counts");
        assert!(landing().await, "the word still counts");
        app.public_words.age(10);
        assert_eq!(app.reads(None, "acme-web", None).await, Reads::No);
        assert!(!landing().await, "the landing page after the word");
        assert!(page(None).await.is_some(), "its page after the word");
        let answer = page(Some(kims)).await.map(|r| r.status());
        assert_eq!(answer, Some(StatusCode::FORBIDDEN));
    }

    /// A workshop with one factory, whose repository `site` reaches, and a
    /// person the code host knows.
    fn one_factory(
        d: &testing::TestDir,
        site: impl Fn(&World) -> Faulty<FakeSite>,
    ) -> (Arc<App>, auth::Person) {
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let world = World::new().private().person(person.key(), "person-1");
        (shop(d, site(&world)).0, person)
    }

    /// A question that got no word is asked again after half a minute.
    #[tokio::test]
    async fn no_word_is_kept_for_half_a_minute() {
        let d = testing::TestDir::new("reader-doubt");
        let (app, person) = one_factory(&d, |world| Faulty::new(FakeSite::new(world)));
        let late = ticket_acts::Reply {
            status: 502,
            body: Value::Null,
            signed_out: false,
        };
        let f = "acme-web";
        tokio::time::pause();
        app.rights.ended(f, &person, Duration::ZERO, Err(&late));
        for (more, said) in [(0, Reads::Unsure), (29, Reads::Unsure), (2, Reads::Yes)] {
            tokio::time::advance(Duration::from_secs(more)).await;
            assert_eq!(app.reads(Some(&person), f, None).await, said, "{more}");
        }
    }

    /// A page asks for a word again beside, a minute before its end, and shows
    /// the factory meanwhile. Before that minute it asks nothing.
    #[tokio::test]
    async fn a_page_has_a_word_asked_for_again_before_its_end() {
        let d = testing::TestDir::new("reader-beside");
        let site = OnceLock::new();
        let (app, person) = one_factory(&d, |world| {
            let counts = site.get_or_init(|| Faulty::new(FakeSite::new(world)));
            counts.clone()
        });
        let asked = || site.get().unwrap().calls(Op::CodeHost(CodeHostOp::Facts));
        let (f, start) = ("acme-web", net::now() - 1000);
        TIME.set(Some(start));
        assert!(app.readable(Some(&person)).await.unwrap().has(f));
        for (after, at, questions) in [(239, 0, 1), (240, 240, 2), (479, 240, 2), (480, 480, 3)] {
            TIME.set(Some(start + after));
            let began = std::time::Instant::now();
            loop {
                assert!(app.readable_now(Some(&person)).has(f), "{after}");
                // One is under way from the look that asks it.
                if at != after {
                    assert!(lock(&app.asking.0).is_empty(), "asked at {after}");
                }
                if app.word(&person, f).unwrap().0 == start + at {
                    break;
                }
                let waited = began.elapsed();
                assert!(waited < Duration::from_secs(10), "no new word at {after}");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            assert_eq!(asked(), questions, "{after}");
        }
    }

    /// Who needs a word that is still kept does not wait behind the question
    /// that asks for it again.
    #[tokio::test]
    async fn a_kept_word_is_not_waited_for() {
        let d = testing::TestDir::new("reader-turn");
        let (app, person) = one_factory(&d, |world| Faulty::new(FakeSite::new(world)));
        let auth = app.auth.get().unwrap();
        auth.session_for(person.clone(), now()).unwrap();
        assert!(app.press_gate(&person, "acme-web").await.is_none());
        let _asks_again = app.rights.turn("acme-web", &person).await;
        let gate = app.press_gate(&person, "acme-web");
        let soon = tokio::time::timeout(Duration::from_secs(5), gate).await;
        assert!(soon.expect("it waits for the question").is_none());
    }

    /// A token the code host refuses is no doubt that is kept: the same person
    /// may sign in again at once.
    #[tokio::test]
    async fn a_refused_token_is_not_kept_for_the_next_sign_in() {
        let d = testing::TestDir::new("reader-refused");
        let (app, person) = one_factory(&d, |world| {
            let refused = Faulty::new(FakeSite::new(world));
            refused.on(Op::CodeHost(CodeHostOp::Facts), Fault::SignedOut)
        });
        let f = "acme-web";
        assert_eq!(app.reads(Some(&person), f, None).await, Reads::SignedOut);
        let kept = app.rights.unsure(f, &person, Duration::MAX);
        assert!(kept.is_none());
    }

    /// A person whom the code host refuses the question is in doubt and no
    /// reader who was looked up. The program is told what the page says.
    #[tokio::test]
    async fn a_question_without_a_word_is_a_doubt() {
        let d = testing::TestDir::new("reader-second");
        let (app, person) = one_factory(&d, |world| {
            let no_word = Faulty::new(FakeSite::new(world));
            no_word.on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
        });
        let refused = app.read_gate(&person, "acme-web").await.unwrap();
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
        assert!(is_doubt(&refused));
        let told = app.program_gate(&person, "acme-web").await.unwrap();
        assert_eq!(told.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            logbook::sentence(told, "").await,
            logbook::sentence(refused, "none").await
        );
    }

    /// A name that is no factory is said to a person alone, and not before
    /// the factories are read.
    #[tokio::test]
    async fn a_name_that_is_no_factory_is_told_to_a_person() {
        let d = testing::TestDir::new("reader-none");
        let (app, person) = one_factory(&d, |world| Faulty::new(FakeSite::new(world)));
        let reads = async |who, f| app.reads(who, f, None).await;
        assert_eq!(reads(Some(&person), "no-such").await, Reads::NoFactory);
        assert_eq!(reads(None, "no-such").await, Reads::No);
        app.set_known(Known::default());
        for f in ["no-such", "acme-web"] {
            assert_eq!(reads(Some(&person), f).await, Reads::Unsure);
            assert_eq!(reads(None, f).await, Reads::No);
        }
    }

    /// Somebody not signed in is told that something is still to come while the
    /// word of a repository was not read yet, and not of a private one.
    #[tokio::test]
    async fn a_public_word_that_is_not_read_yet_is_still_to_come() {
        let d = testing::TestDir::new("reader-ahead");
        let (app, _) = one_factory(&d, |world| Faulty::new(FakeSite::new(world)));
        assert!(app.readable(None).await.unwrap().asking);
        let sites = &app.tickets.get().unwrap().sites;
        app.read_public_words(sites).await;
        let may = app.readable(None).await.unwrap();
        assert!(!may.asking && !may.has("acme-web"));
    }

    /// The workshop of acme-web, whose repository is public, and of
    /// acme-api, whose is private, each with its chat and its host site, and
    /// the cookie of kim, who holds no role in either repository.
    async fn door(d: &testing::TestDir) -> (Arc<App>, String) {
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let names = ["acme-web", "acme-api"].map(str::to_owned);
        let tab = |f: &String| (f.clone(), Arc::new(Still) as Arc<dyn Sink>);
        let tabs = names.iter().map(tab).collect();
        let app = App::new(store, broadcast::channel(16).0, tabs);
        let sites = auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        };
        let auth = Auth::new(sites).with_factories(names.clone());
        let auth = Arc::new(auth.with_host_sites(true));
        app.sign_in_with(Arc::clone(&auth));
        app.set_known(Known {
            factories: names.clone().into(),
            repos: names
                .clone()
                .map(|f| (f.clone(), format!("acme/{f}")))
                .into(),
            endpoints: Vec::new(),
        });
        let kim = auth::Person::new("kim".into(), "kims-token".into());
        let worlds = [World::new(), World::new().private()];
        let site = |world: World| {
            let world = world.person(kim.key(), "kim");
            world.clone().ticket(9, |t| t.title("A ticket"));
            Arc::new(FakeSite::new(&world)) as Arc<dyn tehas_ports::Site>
        };
        let setup = |f: &String| TicketSetup {
            factory: f.clone(),
            repo: format!("acme/{f}"),
            tickets: settings::Tickets::Labels,
            markers: Default::default(),
            machine: Default::default(),
        };
        let setups = names.iter().map(setup).collect();
        let sites = names.into_iter().zip(worlds.map(site)).collect();
        app.keep_tickets(setups, sites);
        app.read_public_words(&app.tickets.get().unwrap().sites)
            .await;
        assert!(app.open_to_anyone("acme-web") && !app.open_to_anyone("acme-api"));
        let id = auth.session_for(kim, now()).unwrap();
        (app, format!("{}={id}", auth::COOKIE))
    }

    /// What the workshop answers a GET of `path` on `host` that came from
    /// `peer`, with the headers `with`: its status and its body.
    async fn answer(
        app: &Arc<App>,
        host: &str,
        path: &str,
        peer: &str,
        with: &[(&str, &str)],
    ) -> (StatusCode, String) {
        let mut req = Request::get(path).header(header::HOST, host);
        for (k, v) in with {
            req = req.header(*k, *v);
        }
        let mut req = req.body(axum::body::Body::empty()).unwrap();
        let peer: SocketAddr = peer.parse().unwrap();
        let from = caller::CameFrom(Some(peer.ip().into()), false);
        req.extensions_mut().insert(from);
        req.extensions_mut().insert(Peer);
        let answer = Arc::clone(app).ask_door(req).await;
        let status = answer.status();
        // A stream that is open has no end to wait for: what it says at once.
        let (mut body, mut said) = (answer.into_body(), Vec::new());
        let wait = Duration::from_millis(500);
        while let Ok(Some(block)) = tokio::time::timeout(wait, body.frame()).await {
            said.extend_from_slice(&block.unwrap().into_data().unwrap_or_default());
        }
        (status, String::from_utf8_lossy(&said).into_owned())
    }

    /// Whether a GET of `path` on `host` gets past the door.
    async fn passes(app: &Arc<App>, host: &str, path: &str, cookie: Option<&str>) -> bool {
        let mut req = Request::get(path).header(header::HOST, host);
        if let Some(c) = cookie {
            req = req.header(header::COOKIE, c);
        }
        let req = req.body(axum::body::Body::empty()).unwrap();
        let (headers, path) = (req.headers().clone(), path.to_owned());
        let from = caller::CameFrom::default();
        app.gate_check(&req).is_none()
            && app
                .page_gate(headers, path, String::new(), Method::GET, from)
                .await
                .is_none()
    }

    const LANDING: &str = "industry.tehas";
    const CHAT: &str = "chat.tehas";
    const HOST: &str = "acme-web-host.tehas";

    /// The pages and files that follow the repository.
    const FOLLOWS: [(&str, &str); 16] = [
        (LANDING, "/factory/acme-web"),
        (LANDING, "/factory/acme-web/milestones"),
        (LANDING, "/factory/acme-web/milestones.json"),
        (LANDING, "/factory/acme-web/releases"),
        (LANDING, "/factory/acme-web/releases.json"),
        (LANDING, "/factory/acme-web/usage.json"),
        (LANDING, "/factory/acme-web/live"),
        (LANDING, "/f/acme-web/t/9"),
        (LANDING, "/api/acme-web/ticket/9"),
        (LANDING, "/api/acme-web/ticket/9/events"),
        (CHAT, "/acme-web/ticket/9"),
        (CHAT, "/api/acme-web/ticket/9"),
        (CHAT, "/api/acme-web/ticket/9/events"),
        (HOST, "/ticket/9"),
        (HOST, "/api/ticket/9"),
        (HOST, "/api/ticket/9/events"),
    ];

    /// The chat's, which need a sign-in and the right to read.
    const CHATS: [(&str, &str); 6] = [
        (LANDING, "/chat/acme-web"),
        (CHAT, "/chat/acme-web"),
        (CHAT, "/api/acme-web/lines"),
        (CHAT, "/api/acme-web/events"),
        (CHAT, "/api/acme-web/queue"),
        (CHAT, "/api/acme-web/waits"),
    ];

    /// The words the table of [`page_factory`] itself names, so that one
    /// added to it is asked about here too.
    fn words() -> BTreeSet<&'static str> {
        let table = include_str!("reader.rs");
        let table = table.split_once("pub(super) fn page_factory(").unwrap().1;
        let table = table.split_once("\n}\n").unwrap().0;
        table.split('"').skip(1).step_by(2).collect()
    }

    /// Of every address made of the words of the table, those that follow a
    /// public repository answer without a sign-in, and no other does: the
    /// chat's never. With the word of a private one none does.
    #[tokio::test]
    async fn without_a_sign_in_the_pages_that_follow_the_repository_alone_answer() {
        let words = words();
        for w in ["chat", "lines", "events", "queue", "waits", "live"] {
            assert!(words.contains(w), "{w} is not read from the table");
        }
        let mut paths = BTreeSet::new();
        for (_, path) in FOLLOWS.iter().chain(&CHATS) {
            paths.insert((*path).to_owned());
        }
        for w in &words {
            for path in [
                "/{w}/{f}",
                "/api/{f}/{w}",
                "/{f}/{w}/9",
                "/{f}/{w}",
                "/{w}/9",
            ] {
                paths.insert(path.replace("{w}", w).replace("{f}", "acme-web"));
            }
            for v in &words {
                for path in ["/{w}/{f}/{v}", "/{w}/{f}/{v}/9", "/{w}/{f}/{v}/9/events"] {
                    let path = path.replace("{w}", w).replace("{v}", v);
                    paths.insert(path.replace("{f}", "acme-web"));
                }
            }
        }
        let d = testing::TestDir::new("workshop-door");
        let (app, _) = door(&d).await;
        let mut open = BTreeSet::new();
        for path in &paths {
            for host in [LANDING, CHAT, HOST] {
                if passes(&app, host, path, None).await {
                    open.insert((host, path.as_str()));
                }
                let [host, path] = [host, path].map(|at| at.replace("acme-web", "acme-api"));
                assert!(!passes(&app, &host, &path, None).await, "{host}{path}");
            }
        }
        let mut follow = BTreeSet::from(FOLLOWS);
        // The ticket page's address on the host site, whatever its number.
        follow.insert((HOST, "/ticket/acme-web"));
        assert_eq!(open, follow);
    }

    /// Somebody signed in gets the chat of a public repository without any
    /// role in it, as they get its other pages.
    #[tokio::test]
    async fn somebody_signed_in_gets_the_chat_of_a_public_repository() {
        let d = testing::TestDir::new("workshop-door-signed-in");
        let (app, kims) = door(&d).await;
        for (host, path) in CHATS.iter().chain(&FOLLOWS[..13]) {
            assert!(passes(&app, host, path, Some(&kims)).await, "{host}{path}");
        }
    }

    /// Beside a private repository the chat of a public one answers nobody
    /// who is not signed in either: its page and its calls answer as the
    /// private one's do. The factory page of the public one answers.
    #[tokio::test]
    async fn without_a_sign_in_the_chats_of_two_repositories_answer_alike() {
        let d = testing::TestDir::new("workshop-door-both");
        let (app, _) = door(&d).await;
        let window = [("x-viewer", "w1")];
        for (host, path) in CHATS {
            let path = format!("{path}?viewer=w1");
            let (status, public) = answer(&app, host, &path, "127.0.0.1:9", &window).await;
            let other = path.replace("acme-web", "acme-api");
            let private = answer(&app, host, &other, "127.0.0.1:9", &window).await;
            let public = public.replace("acme-web", "acme-api");
            match host {
                LANDING => assert!(public.contains("/auth/signin?back="), "{path}: {public}"),
                _ if path.starts_with("/chat/") => assert_eq!(status, StatusCode::SEE_OTHER),
                _ => assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}"),
            }
            assert_eq!((status, public), private, "{path}");
        }
        for (f, open) in [("acme-web", true), ("acme-api", false)] {
            let path = format!("/factory/{f}");
            let (_, page) = answer(&app, LANDING, &path, "127.0.0.1:9", &[]).await;
            assert_eq!(!page.contains("/auth/signin?back="), open, "{path}");
        }
    }

    /// Nobody reads a queue here without a sign-in, of a public repository or of a
    /// private one, from this machine or from elsewhere: millwright has a socket.
    #[tokio::test]
    async fn without_a_sign_in_nobody_reads_the_queue() {
        let d = testing::TestDir::new("workshop-door-millwright");
        let (app, _) = door(&d).await;
        let window: &[(&str, &str)] = &[("x-viewer", "w1")];
        for f in ["acme-web", "acme-api"] {
            let path = format!("/api/{f}/queue");
            for (peer, with) in [
                ("127.0.0.1:9", &[][..]),
                ("127.0.0.1:9", window),
                ("192.0.2.7:9", &[][..]),
            ] {
                let got = answer(&app, CHAT, &path, peer, with).await;
                let refused = StatusCode::UNAUTHORIZED;
                assert_eq!(got.0, refused, "{path} from {peer} with {with:?}");
            }
        }
    }

    /// The chat about a ticket that the workshop keeps is for people signed
    /// in, also where the repository is public: without a sign-in the
    /// ticket's page is an empty frame, its JSON and its stream answer 401,
    /// and nothing under it that a GET reaches holds a word of the chat or a
    /// login. A person signed in reads the presses on each site, and no more.
    #[tokio::test]
    async fn without_a_sign_in_no_word_of_a_tickets_kept_chat_is_answered() {
        use workshop_sync::ChatKind;
        let d = testing::TestDir::new("workshop-door-ticket");
        let (app, kims) = door(&d).await;
        let whose = |login| Whose { login, account: "" };
        for f in ["acme-web", "acme-api"] {
            for (login, kind, text) in [
                ("kim", ChatKind::Say, "marmalade of kim"),
                ("kim", ChatKind::Assistant, "a persimmon in reply"),
                ("kim", ChatKind::Assistant, "Is it the quince?"),
                ("wrenna", ChatKind::Press, "wrenna pressed the tamarind"),
            ] {
                app.store
                    .chat_add(f, 9, whose(login), now(), kind, text)
                    .unwrap();
            }
        }
        let words = [
            "marmalade",
            "persimmon",
            "quince",
            "tamarind",
            "wrenna",
            "kim",
        ];
        let held = |body: &str| -> Vec<&str> {
            let held = words.iter().filter(|w| body.contains(**w));
            held.copied().collect()
        };
        // The host's site has a session of its own, by the hand-off.
        let auth = &app.auth.get().unwrap().auth;
        let there = auth.host_site("acme-web").unwrap();
        let asked = auth.ask(&there, "/ticket/9", now(), None).unwrap();
        let state = asked.url.split_once("state=").unwrap().1;
        let to = auth.pass(state, Some(&kims), now()).unwrap().unwrap();
        let code = to.split_once("code=").unwrap().1;
        let nonce = format!("{}={}", auth::NONCE, asked.nonce);
        let (id, _) = auth.take(&there, code, Some(&nonce), now()).unwrap();
        let kims_there = format!("{}={id}", auth::COOKIE);

        let mut wrong = Vec::new();
        for (host, page, api, cookie) in [
            (LANDING, "/f/acme-web/t/9", "/api/acme-web/ticket/9", &kims),
            (CHAT, "/acme-web/ticket/9", "/api/acme-web/ticket/9", &kims),
            (HOST, "/ticket/9", "/api/ticket/9", &kims_there),
        ] {
            let mut asks = vec![(page.to_owned(), StatusCode::OK)];
            asks.push((api.to_owned(), StatusCode::UNAUTHORIZED));
            asks.push((format!("{api}/events"), StatusCode::UNAUTHORIZED));
            for rest in [
                "", "say", "act", "chat", "logbook", "files", "text", "events/1",
            ] {
                asks.push((format!("{api}/{rest}"), StatusCode::NOT_FOUND));
            }
            for (path, status) in asks {
                let got = answer(&app, host, &path, "192.0.2.7:9", &[]).await;
                if got.0 != status || !held(&got.1).is_empty() {
                    wrong.push(format!("{host}{path}: {} {:?}", got.0, held(&got.1)));
                }
                let [host, path] = [host, &path].map(|at| at.replace("acme-web", "acme-api"));
                let got = answer(&app, &host, &path, "192.0.2.7:9", &[]).await;
                if !held(&got.1).is_empty() {
                    wrong.push(format!("{host}{path}: {} {:?}", got.0, held(&got.1)));
                }
            }
            let with = [("cookie", cookie.as_str())];
            // Their own login stands in the JSON and not in the stream.
            for (path, seen) in [
                (api.to_owned(), &words[3..]),
                (format!("{api}/events"), &words[3..5]),
            ] {
                let (status, body) = answer(&app, host, &path, "192.0.2.7:9", &with).await;
                assert_eq!(status, StatusCode::OK, "{host}{path}: {body}");
                assert_eq!(held(&body), seen, "{host}{path}: {body}");
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// The read gate asks who somebody is before it looks for the factory:
    /// nobody signed in has the sign-in's answer for a private repository, for
    /// a factory without a chat and for a name that is none, on every site and
    /// for a view, though no gate stands before this one here.
    #[tokio::test]
    async fn the_read_gate_asks_who_it_is_before_it_looks_for_the_factory() {
        let d = testing::TestDir::new("workshop-gate-order");
        let (app, _) = door(&d).await;
        let mut known = lock(&app.board.known).clone();
        known.factories.insert("acme-none".to_owned());
        app.set_known(known);
        let mut wrong = Vec::new();
        for (host, shape, query) in [
            (LANDING, "/factory/{f}", ""),
            (LANDING, "/factory/{f}/releases.json", ""),
            (LANDING, "/factory/{f}/live", ""),
            (LANDING, "/f/{f}/t/9", ""),
            (LANDING, "/chat/{f}", ""),
            (LANDING, "/v/obeya/board", "factory={f}"),
            (CHAT, "/chat/{f}", ""),
            (CHAT, "/{f}/ticket/9", ""),
            (CHAT, "/api/{f}/lines", ""),
            (CHAT, "/api/{f}/events", ""),
            (CHAT, "/api/{f}/queue", ""),
            (CHAT, "/api/{f}/waits", ""),
        ] {
            let mut said = Vec::new();
            for f in ["acme-api", "acme-none", "nowhere"] {
                let mut headers = HeaderMap::new();
                headers.insert(header::HOST, host.parse().unwrap());
                let [path, query] = [shape, query].map(|t| t.replace("{f}", f));
                let from = caller::CameFrom::default();
                let got = app.page_gate(headers, path, query, Method::GET, from).await;
                said.push(match got {
                    None => "let by".to_owned(),
                    Some(r) => {
                        let status = r.status();
                        let body = r.into_body().collect().await.unwrap().to_bytes();
                        let body = String::from_utf8_lossy(&body);
                        format!("{status} {}", body.replace(f, "{f}"))
                    }
                });
            }
            let shut = said[0].starts_with("401")
                || said[0].starts_with("303")
                || said[0].contains("/auth/signin");
            if !shut || said.iter().any(|other| *other != said[0]) {
                let said = said.iter().map(|s| s.chars().take(60).collect::<String>());
                wrong.push(format!("{host}{shape}: {:?}", said.collect::<Vec<_>>()));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
