//! Signing in with GitHub (spec `docs/specs/2026-11-05-ticket-state.md`,
//! "Sign-in"): nothing of the workshop is served without it.
//!
//! The workshop's App signs a person in with GitHub's web flow and keeps their
//! user token in memory only, under a random session id that their browser
//! holds as a cookie (AGENTS.md rule 5). A restart signs everyone out.
//!
//! Each site, the landing site and the chat's, holds its own host-only
//! cookie. A cookie with a `Domain` is refused by browsers on a one-label
//! name such as `tehas`, and where it is taken it would reach every factory's
//! dashboard under the same name. So a person signs in once, on the landing
//! site, and the chat takes its session from there: the chat sends the
//! browser to the landing site's `/auth/pass` with a state, and the landing
//! site, if the person is signed in, sends it back with a one-use code that
//! the chat trades for a cookie of its own. Both sites are this one process,
//! so the code never leaves it, and the chat's nonce cookie ties the code to
//! the browser that asked, as it does a GitHub sign-in.
//!
//! Each factory's ticket pages and their session are on a host site of
//! their own, `<factory>-host.<suffix>` (spec
//! `docs/specs/2026-11-08-host-bridge.md`, "The host site"), a sibling of
//! the factory's site and not a name under it. Its cookie is at `Path=/`,
//! with the `__Host-` prefix on https, and the same hand-off fills it at its
//! `/auth/take`. A factory's own site, `<factory>.<suffix>`, holds no
//! session at all: a script of the factory's could read it there (#816).
//!
//! Obeya is shown in a frame on each factory's dashboard, on a name of its
//! own, where neither site's cookie reaches (tehas-obeya's spec
//! `2026-11-18-obeya.md`, "Sign-in"). The frame opens the landing site's
//! `/auth/frame` in a pop-up with the challenge of a verifier it made and
//! keeps, as PKCE does. The pop-up, signed in, hands the frame a one-use
//! code by `postMessage` to Obeya's origin alone. Obeya trades the code and
//! the verifier, with its key, for a frame session, which the frame sends
//! as a header, never as a cookie. A frame session lives in memory beside
//! the others and ends when its person signs out. Each code and frame
//! session belongs to the program it was made for, its [`Seat`], and only
//! that program's routes take it.
//!
//! The rules about cookies, states and where a person may be sent back to
//! are pure, here, so they are tested without a browser. GitHub's side of
//! the web flow, its sign-in page and the code's exchange, is the caller's:
//! [`Auth::start`] takes the link the caller made for a state, and
//! [`Auth::finish`] hands back the checked code for the caller to trade
//! (the workshop does both through tehas's identity port, I4 slice 20a), so
//! this crate holds no GitHub client and no forge settings.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine;
use redact::Secret;
use settings::secrets::{random_id, same};
use sha2::{Digest, Sha256};
pub use site::callback;

/// The cookie that holds a session id.
pub const COOKIE: &str = "industry_session";
/// The cookie that ties a sign-in to the browser that started it, so no one
/// can hand a person a callback that signs them in as someone else.
pub const NONCE: &str = "industry_signin";
/// [`COOKIE`] on an https host site. A browser takes a `__Host-` cookie only
/// from that origin itself, over https, at `Path=/` and with no `Domain`, so
/// no other name under the suffix can set one the host site reads.
pub const HOST_COOKIE: &str = "__Host-industry_session";
/// [`NONCE`] on an https host site, for the same reason.
pub const HOST_NONCE: &str = "__Host-industry_signin";
/// How long a sign-in may take, from the button to GitHub's answer, in seconds.
pub const STATE_TTL: i64 = 600;
/// How long the chat has to take a code the landing site handed it, in seconds.
pub const HANDOFF_TTL: i64 = 60;
/// How long a session lives without a request, in seconds.
pub const IDLE: i64 = 12 * 3600;
/// The most sign-ins kept under way at once. A full table drops its oldest,
/// so a flood of starts delays no one but the oldest of them.
pub const STATES_MAX: usize = 1024;
/// The most sign-ins whose codes are traded at once. Each is a connection to
/// the adapter host of the home row, which takes 16 callers at once: this is
/// half of them, so the other half is left to the rest of the workshop.
pub const TRADES_MAX: usize = 8;
/// A signed-in person: their GitHub login and account id, the kept end of
/// their user token, and the Secret of it, which the pages write to GitHub
/// with. The token lives in this process's memory alone: nothing of it goes
/// to a keyring, a folder or a file, and a restart leaves nothing to sweep.
/// The key is the session's own: a random word made with the person, for it
/// rides in the adapter's frames while the cookie must not. Two browsers of
/// one person are two sessions with two keys and two tokens. The `Debug` of
/// a person shows the token as `Secret(..)` and nothing of it elsewhere.
#[derive(Clone, Debug)]
pub struct Person {
    pub login: String,
    /// GitHub's account id, as the exchange answered it. The sessions a
    /// test opens without a sign-in carry one account of their own.
    account: String,
    token: Secret,
    /// The token's true end, in seconds since the epoch, as the gateway
    /// answered it. The sessions a test opens end far away.
    ends: i64,
    /// The session's key: what the workshop's lender knows this person by.
    key: String,
    /// Whether the Interface's program holds the sign-in, by a handle.
    by_handle: bool,
    /// Which sign-in of this run it is, counted from the first; 0 before it is
    /// opened.
    nth: u64,
    /// The last sign-in there was when this was looked up; every one there is,
    /// where it was not.
    seen: u64,
}

/// How many sign-ins were opened in this run. Sessions are in memory only, so
/// both begin anew with the process.
static SIGN_INS: AtomicU64 = AtomicU64::new(0);

impl Person {
    /// A person with a token, for a test and for the hand-offs of one
    /// already signed in: account "1", an account of the test's own, and
    /// a kept end far away.
    pub fn new(login: String, token: String) -> Person {
        Person::signed_in(login, "1".into(), token, i64::MAX)
    }

    /// The person the gateway's exchange answered, whose token is good as
    /// `account` until `ends`, the true end it answered.
    pub fn signed_in(login: String, account: String, token: String, ends: i64) -> Person {
        Person {
            login,
            account,
            token: Secret::new(token),
            ends,
            // A key without randomness would let one session lend another
            // browser's token, so the word comes from the system's source
            // and the process stops when that one cannot answer.
            key: random_id().expect("the system hands out random words"),
            by_handle: false,
            nth: 0,
            seen: u64::MAX,
        }
    }

    /// The same person, whose sign-in opens now.
    #[must_use]
    pub fn opened(self) -> Person {
        let nth = SIGN_INS.fetch_add(1, Ordering::SeqCst) + 1;
        Person { nth, ..self }
    }

    /// The same person, looked up now: who asks the code host with their token
    /// does this right before, so that [`Auth::end_refused`] knows when the
    /// question began. The order is a count, never the clock.
    #[must_use]
    pub fn looked_up(&self) -> Person {
        Person {
            seen: SIGN_INS.load(Ordering::SeqCst),
            ..self.clone()
        }
    }

    /// Whether the refusal of `asked`'s token may end this sign-in of the same
    /// person: not another one that opened after the question began.
    pub fn was_there_for(&self, asked: &Person) -> bool {
        self.key == asked.key || self.nth <= asked.seen
    }

    /// The same person, for a sign-in that a handle names.
    pub fn held_by_handle(self) -> Person {
        Person {
            by_handle: true,
            ..self
        }
    }

    /// Whether a handle names the sign-in.
    pub fn by_handle(&self) -> bool {
        self.by_handle
    }

    /// The person's GitHub token, for a write made as them.
    pub fn token(&self) -> &str {
        self.token.expose()
    }

    /// GitHub's account id, for the person token the lender lends.
    pub fn account(&self) -> &str {
        &self.account
    }

    /// The token's true end, in seconds since the epoch.
    pub fn ends(&self) -> i64 {
        self.ends
    }

    /// The session's key: what the lender knows this person by.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// True when the token's kept end has come: nothing is lent after it,
    /// and the session goes with it.
    pub fn ended(&self, now: i64) -> bool {
        now >= self.ends
    }
}

/// The workshop's sites as a browser reaches them, from the settings.
#[derive(Debug, Clone)]
pub struct Sites {
    /// The landing site's origin as a browser reaches it (`[workshop] url`).
    /// The chat's site is the same with `chat` for `industry`.
    pub origin: String,
}

impl Sites {
    /// The origin of the landing site, or of the chat's.
    pub fn site(&self, chat: bool) -> String {
        let landing = self.origin.trim_end_matches('/').to_owned();
        if chat {
            settings::dashboard_origin(&landing, settings::CHAT_NAME).unwrap_or(landing)
        } else {
            landing
        }
    }
}

struct Pending {
    at: i64,
    nonce: String,
    /// The site it started on, which GitHub sends the person back to.
    site: String,
    path: String,
}

struct Kept {
    person: Person,
    last: i64,
    /// The session this one was handed from, or its own id: sign-out ends
    /// every session of a family, so signing out on one site signs out on both.
    family: String,
}

/// A landing session handed to an asking site, until that site takes it.
struct Handoff {
    at: i64,
    /// The site that asked, the only one that may take it.
    site: String,
    nonce: String,
    path: String,
    person: Person,
    family: String,
}

/// The program a frame's code and session are for: an annex, by the name
/// `[annex.<name>]` registers it under. Both are kept with that name, so
/// one annex's code or session is nothing at another's.
#[derive(Clone, Copy, Debug)]
pub enum Seat<'a> {
    /// Obeya's, the annex of [`settings::view::annex::NAME`].
    Obeya,
    /// The annex of this name.
    Annex(&'a str),
}

impl<'a> Seat<'a> {
    /// The annex's name: what two seats are compared by.
    pub fn name(self) -> &'a str {
        match self {
            Seat::Obeya => settings::view::annex::NAME,
            Seat::Annex(name) => name,
        }
    }
}

/// A code handed to a program's frame, until the program takes it.
struct FrameCode {
    at: i64,
    /// The name of the seat it was made for.
    seat: String,
    challenge: String,
    person: Person,
}

/// A session a program's frame holds, sent as a header.
struct Frame {
    /// The name of the seat it is for.
    seat: String,
    person: Person,
    last: i64,
}

/// The sign-ins under way and the sessions, in memory.
pub struct Auth {
    pub sites: Sites,
    states: Mutex<HashMap<String, Pending>>,
    sessions: Mutex<HashMap<String, Kept>>,
    handoffs: Mutex<HashMap<String, Handoff>>,
    frame_codes: Mutex<HashMap<String, FrameCode>>,
    frames: Mutex<HashMap<String, Frame>>,
    /// How many codes are being traded now.
    trades: Arc<AtomicUsize>,
    /// The factories of `[workshop]`, whose sites may ask for a hand-off.
    factories: BTreeSet<String>,
    /// Whether each factory's ticket pages are on its host site, and its
    /// factory site holds no session.
    host_sites: bool,
    /// Where the rules take their ids.
    ids: Arc<dyn IdSource>,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Auth")
            .field("sites", &self.sites)
            .finish_non_exhaustive()
    }
}

/// A sign-in GitHub sent back that this server started: the code to trade
/// for the person, and the path to go back to.
pub struct Finished {
    pub code: String,
    pub path: String,
}

// The code is left out: it is a credential until it is traded.
impl fmt::Debug for Finished {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Finished")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// A sign-in under way: where to send the browser, and the nonce cookie to
/// set on it.
#[derive(Debug)]
pub struct Started {
    pub url: String,
    pub nonce: String,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the rules take their ids: the state, the nonce, the session ids
/// and the codes. [`Auth::new`] gives the system's, from
/// [`settings::secrets::random_id`]; a test passes one of its own, so a
/// flow can be tested without real randomness.
pub trait IdSource: Send + Sync {
    /// The next id, in the shape the rules keep: 64 lowercase hex
    /// characters, so a cookie holding one reads back. In production an id
    /// must be unguessable and never repeat: whoever holds a session's id is
    /// its person, and a repeated id would replace another's session. The
    /// rules check neither.
    fn next_id(&self) -> Result<String, String>;
}

/// The system's source, what [`Auth::new`] gives the rules. The only one
/// production uses.
struct SystemIds;

impl IdSource for SystemIds {
    fn next_id(&self) -> Result<String, String> {
        random_id()
    }
}

/// One of the [`TRADES_MAX`] places, given back when it is dropped, however
/// the trade ends.
#[derive(Debug)]
pub struct Trade(Arc<AtomicUsize>);

impl Drop for Trade {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Auth {
    /// A place to trade a code in, or None when each is taken.
    pub fn trade(&self) -> Option<Trade> {
        let one_more = |n| (n < TRADES_MAX).then_some(n + 1);
        self.trades
            .try_update(Ordering::AcqRel, Ordering::Acquire, one_more)
            .ok()
            .map(|_| Trade(Arc::clone(&self.trades)))
    }

    pub fn new(sites: Sites) -> Auth {
        Auth {
            sites,
            states: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            handoffs: Mutex::new(HashMap::new()),
            frame_codes: Mutex::new(HashMap::new()),
            frames: Mutex::new(HashMap::new()),
            trades: Arc::default(),
            factories: BTreeSet::new(),
            host_sites: false,
            ids: Arc::new(SystemIds),
        }
    }

    /// The same sign-in, with `ids` handing out its ids instead of the
    /// system's. For a test that wants to know them; the workshop keeps
    /// what [`Auth::new`] gave.
    pub fn with_ids(mut self, ids: impl IdSource + 'static) -> Auth {
        self.ids = Arc::new(ids);
        self
    }

    /// The same sign-in, with each factory's ticket pages on its host site,
    /// `<factory>-host.<suffix>` ([`settings::HOST_LABEL`]), when `on`.
    pub fn with_host_sites(mut self, on: bool) -> Auth {
        self.host_sites = on;
        self
    }

    /// The origin of `factory`'s host site, when there are host sites and it
    /// is a factory of `[workshop]`.
    pub fn host_site(&self, factory: &str) -> Option<String> {
        if !self.host_sites || !self.factories.contains(factory) {
            return None;
        }
        settings::host_origin(&self.sites.site(false), factory)
    }

    /// The factory whose host site's first label is `first`, if any.
    pub fn host_factory(&self, first: &str) -> Option<&str> {
        let f = first
            .strip_suffix(settings::HOST_LABEL)
            .filter(|_| self.host_sites)?;
        self.factories.get(f).map(String::as_str)
    }

    /// Whether `site` is a host site of ours.
    fn is_host_site(&self, site: &str) -> bool {
        site.split_once("://")
            .and_then(|(_, rest)| rest.split(['.', ':']).next())
            .and_then(|first| self.host_factory(first))
            .and_then(|f| self.host_site(f))
            .is_some_and(|h| h == site)
    }

    /// The names of the session's and the nonce's cookies on `site`.
    pub fn names(&self, site: &str) -> (&'static str, &'static str) {
        if self.is_host_site(site) {
            host_names(site)
        } else {
            (COOKIE, NONCE)
        }
    }

    /// The same sign-in, with a site of its own for each of `factories`,
    /// the factories of `[workshop]`. None given, no factory site signs in.
    pub fn with_factories(mut self, factories: impl IntoIterator<Item = String>) -> Auth {
        self.factories = factories.into_iter().collect();
        self
    }

    /// The origin of `factory`'s site, `<factory>.<suffix>` as the landing
    /// site's origin names the suffix, when it is a factory of `[workshop]`
    /// and the landing site's origin has the shape that names one.
    pub fn factory_site(&self, factory: &str) -> Option<String> {
        if !self.factories.contains(factory) {
            return None;
        }
        settings::dashboard_origin(&self.sites.site(false), factory)
    }

    /// Where a site that may ask for a hand-off takes its code: the chat
    /// site's or a host site's `/auth/take`. None for any other origin, a
    /// factory's own site among them, which holds no session.
    fn take_path(&self, site: &str) -> Option<&'static str> {
        (site == self.sites.site(true) || self.is_host_site(site)).then_some("/auth/take")
    }

    /// The person a request's `Cookie` header names, if their session is
    /// live; a live session's clock starts again.
    pub fn person(&self, cookie_header: Option<&str>, now: i64) -> Option<Person> {
        self.person_named(COOKIE, cookie_header, now)
    }

    /// [`Auth::person`] on `site`, by the cookie of its session's name: on
    /// an https host site the `__Host-` one alone.
    pub fn person_at(&self, site: &str, cookie_header: Option<&str>, now: i64) -> Option<Person> {
        self.person_named(self.names(site).0, cookie_header, now)
    }

    fn person_named(&self, name: &str, cookie_header: Option<&str>, now: i64) -> Option<Person> {
        let id = session_named(cookie_header?, name)?;
        let mut sessions = lock(&self.sessions);
        let kept = sessions.get_mut(id)?;
        if now - kept.last > IDLE {
            sessions.remove(id);
            return None;
        }
        if kept.person.ended(now) {
            // The kept end is end_login's second reason, beside the
            // refusal it answers today: the token died in the middle of
            // the person's day, so every session of the login goes and
            // the person sees the sign-in page again.
            let login = kept.person.login.clone();
            drop(sessions);
            self.end_login(&login);
            return None;
        }
        kept.last = now;
        Some(kept.person.looked_up())
    }

    /// The person of the session or frame made with `key`, the session's
    /// own random word: the door the workshop's lender lends through. A
    /// token that reached its kept end lends nothing and ends its login
    /// on the way out, so a press after the end answers the one sentence.
    pub fn person_by_key(&self, key: &str, now: i64) -> Option<Person> {
        let found = lock(&self.sessions)
            .values()
            .find(|k| k.person.key() == key)
            .map(|k| k.person.looked_up())
            .or_else(|| {
                lock(&self.frames)
                    .values()
                    .find(|f| f.person.key() == key)
                    .map(|f| f.person.looked_up())
            })?;
        if found.ended(now) {
            self.end_login(&found.login);
            return None;
        }
        Some(found)
    }

    /// GitHub's sign-in for someone on `site` who will come back to `path`
    /// there. The state and the nonce come from the Auth's [`IdSource`],
    /// random from [`Auth::new`]; the state goes to GitHub,
    /// in the link `link` makes of it (the caller's, for `site`'s
    /// callback), the nonce only to this browser.
    pub fn start(
        &self,
        site: &str,
        path: &str,
        now: i64,
        link: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Started, String> {
        let (state, nonce) = self.pend(site, path, now)?;
        let url = link(&state).inspect_err(|_| {
            lock(&self.states).remove(&state);
        })?;
        Ok(Started { url, nonce })
    }

    /// A sign-in under way on `site`, back to `path`: its state and nonce.
    fn pend(&self, site: &str, path: &str, now: i64) -> Result<(String, String), String> {
        let state = self.ids.next_id()?;
        let nonce = self.ids.next_id()?;
        let mut states = lock(&self.states);
        states.retain(|_, p| now - p.at <= STATE_TTL);
        while states.len() >= STATES_MAX {
            let Some(oldest) = states
                .iter()
                .min_by_key(|(_, p)| p.at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            states.remove(&oldest);
        }
        states.insert(
            state.clone(),
            Pending {
                at: now,
                nonce: nonce.clone(),
                site: site.to_owned(),
                path: path.to_owned(),
            },
        );
        Ok((state, nonce))
    }

    /// The asking site's side of a hand-off, for someone on `site` without
    /// a session who will come back to `path` there: the landing site's
    /// `/auth/pass` for a new state, and the nonce cookie to set on `site`.
    /// `site` is the chat site's origin or a host site's; any other is
    /// refused.
    pub fn ask(&self, site: &str, path: &str, now: i64) -> Result<Started, String> {
        if self.take_path(site).is_none() {
            return Err(format!("{site} may not ask for a hand-off"));
        }
        let (state, nonce) = self.pend(site, path, now)?;
        Ok(Started {
            url: format!("{}/auth/pass?state={state}", self.sites.site(false)),
            nonce,
        })
    }

    /// The landing site's side: `state` is one an asking site gave out, and
    /// the request's cookie is the landing session to hand over. Without a
    /// live session it is `Ok(None)`, and the state is kept for after the
    /// person signs in. With one, the state is used up and the answer is
    /// where to send the browser: the asking site's take with a one-use
    /// code.
    pub fn pass(
        &self,
        state: &str,
        cookie_header: Option<&str>,
        now: i64,
    ) -> Result<Option<String>, String> {
        let refused =
            || "the hand-off is not one a site of ours started, or it took too long".to_owned();
        let (site, take) = {
            let states = lock(&self.states);
            let pending = states.get(state).ok_or_else(refused)?;
            // A GitHub sign-in's state names the landing site, which takes
            // no hand-off.
            let take = self.take_path(&pending.site).ok_or_else(refused)?;
            if now - pending.at > STATE_TTL {
                return Err(refused());
            }
            (pending.site.clone(), take)
        };
        let Some(id) = cookie_header.and_then(session_of) else {
            return Ok(None);
        };
        let Some(person) = self.person(cookie_header, now) else {
            return Ok(None);
        };
        let family = lock(&self.sessions)
            .get(id)
            .map(|k| k.family.clone())
            .ok_or_else(refused)?;
        let pending = lock(&self.states).remove(state).ok_or_else(refused)?;
        let handoff_site = site.clone();
        let code = self.ids.next_id()?;
        let mut handoffs = lock(&self.handoffs);
        handoffs.retain(|_, h| now - h.at <= HANDOFF_TTL);
        while handoffs.len() >= STATES_MAX {
            let Some(oldest) = handoffs
                .iter()
                .min_by_key(|(_, h)| h.at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            handoffs.remove(&oldest);
        }
        handoffs.insert(
            code.clone(),
            Handoff {
                at: now,
                site,
                nonce: pending.nonce,
                path: pending.path,
                person,
                family,
            },
        );
        Ok(Some(format!("{}{take}?code={code}", handoff_site)))
    }

    /// `site`, the chat site or a host site, takes a code the landing
    /// site handed it: once, within [`HANDOFF_TTL`] seconds, only on the
    /// site that asked, and only in the browser holding the nonce of the
    /// hand-off it asked for. Opens that site's session, of the same family
    /// as the landing one. Returns the session id and the path to go back
    /// to.
    pub fn take(
        &self,
        site: &str,
        code: &str,
        cookie_header: Option<&str>,
        now: i64,
    ) -> Result<(String, String), String> {
        let refused =
            || "the hand-off is not one this browser asked for, or it took too long".to_owned();
        let handoff = lock(&self.handoffs).remove(code).ok_or_else(refused)?;
        let nonce = cookie_header.and_then(|h| cookie_of(h, self.names(site).1));
        if now - handoff.at > HANDOFF_TTL
            || handoff.site != site
            || nonce != Some(handoff.nonce.as_str())
        {
            return Err(refused());
        }
        let id = self.open(handoff.person, Some(handoff.family), now)?;
        Ok((id, handoff.path))
    }

    /// A session for `person`: what the caller opens once the code
    /// [`Auth::finish`] gave was traded for them, or a test with a token
    /// had some other way. Returns the session id the cookie carries.
    pub fn open_session(&self, person: Person, now: i64) -> Result<String, String> {
        self.open(person, None, now)
    }

    /// A new session for `person`, of `family` or a family of its own.
    fn open(&self, person: Person, family: Option<String>, now: i64) -> Result<String, String> {
        let id = self.ids.next_id()?;
        // A session of a family is of the sign-in it was handed from.
        let person = match family {
            Some(_) => person,
            None => person.opened(),
        };
        let mut sessions = lock(&self.sessions);
        sessions.retain(|_, k| now - k.last <= IDLE);
        sessions.insert(
            id.clone(),
            Kept {
                person,
                last: now,
                family: family.unwrap_or_else(|| id.clone()),
            },
        );
        Ok(id)
    }

    /// GitHub's answer on `site`. The state must be one this server gave
    /// out, once, in the last [`STATE_TTL`] seconds, for this site, and the
    /// browser must hold its nonce. Returns the code, for the caller to
    /// trade for the person and open their session with
    /// [`Auth::open_session`], and the path to go back to. Nothing is
    /// traded for a code of another shape.
    pub fn finish(
        &self,
        site: &str,
        code: &str,
        state: &str,
        cookie_header: Option<&str>,
        now: i64,
    ) -> Result<Finished, String> {
        let refused =
            || "the sign-in is not one this browser started, or it took too long".to_owned();
        let pending = lock(&self.states).remove(state).ok_or_else(refused)?;
        let nonce = cookie_header.and_then(|h| cookie_of(h, NONCE));
        if now - pending.at > STATE_TTL
            || pending.site != site
            || nonce != Some(pending.nonce.as_str())
        {
            return Err(refused());
        }
        if code.is_empty()
            || !code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("the sign-in's answer holds no code".into());
        }
        Ok(Finished {
            code: code.to_owned(),
            path: pending.path,
        })
    }

    /// Forgets the session the cookie names, and every session of its
    /// family: the landing one and those handed from it to the chat. Every
    /// frame session of its person ends too: a frame's session is not tied
    /// to one browser's cookie, so it goes with the person.
    pub fn sign_out(&self, cookie_header: Option<&str>) {
        self.sign_out_named(COOKIE, cookie_header);
    }

    /// [`Auth::sign_out`] on `site`, by its session cookie's name.
    pub fn sign_out_at(&self, site: &str, cookie_header: Option<&str>) {
        self.sign_out_named(self.names(site).0, cookie_header);
    }

    fn sign_out_named(&self, name: &str, cookie_header: Option<&str>) {
        let Some(id) = cookie_header.and_then(|h| session_named(h, name)) else {
            return;
        };
        let mut sessions = lock(&self.sessions);
        let Some((family, login)) = sessions
            .get(id)
            .map(|k| (k.family.clone(), k.person.login.clone()))
        else {
            return;
        };
        sessions.retain(|_, k| k.family != family);
        drop(sessions);
        let its = |p: &Person| p.login.eq_ignore_ascii_case(&login);
        lock(&self.frame_codes).retain(|_, c| !its(&c.person));
        lock(&self.frames).retain(|_, f| !its(&f.person));
    }

    /// Ends every session of `login`, and its frames: the kept end of the
    /// token has come, so the next press has to go through the sign-in again.
    pub fn end_login(&self, login: &str) {
        self.end_where(|p| p.login.eq_ignore_ascii_case(login));
    }

    /// GitHub no longer takes the token of `asked`, as a call looked them up
    /// before it asked: ends the sessions of that login up to the question,
    /// with their frames. One made since has a newer token and stays.
    pub fn end_refused(&self, asked: &Person) {
        let its = |p: &Person| p.key() == asked.key();
        let lasts = lock(&self.sessions).values().any(|k| its(&k.person))
            || lock(&self.frames).values().any(|f| its(&f.person));
        if lasts {
            self.end_where(|p| {
                p.login.eq_ignore_ascii_case(&asked.login) && p.was_there_for(asked)
            });
        }
    }

    /// Ends the sessions of whom `its` names, and their frames.
    fn end_where(&self, its: impl Fn(&Person) -> bool) {
        lock(&self.sessions).retain(|_, k| !its(&k.person));
        lock(&self.frame_codes).retain(|_, c| !its(&c.person));
        lock(&self.frames).retain(|_, f| !its(&f.person));
    }

    /// A one-use code for `seat`'s frame, for `person`, bound to the
    /// `challenge` the frame sent: good for [`HANDOFF_TTL`] seconds.
    pub fn frame_code(
        &self,
        seat: Seat<'_>,
        person: &Person,
        challenge: &str,
        now: i64,
    ) -> Result<String, String> {
        let code = self.ids.next_id()?;
        let mut codes = lock(&self.frame_codes);
        codes.retain(|_, c| now - c.at <= HANDOFF_TTL);
        // Each program has its own room for them: a flood of one's codes
        // drops none of another's.
        let its = |c: &FrameCode| c.seat == seat.name();
        while codes.values().filter(|c| its(c)).count() >= STATES_MAX {
            let Some(oldest) = codes
                .iter()
                .filter(|(_, c)| its(c))
                .min_by_key(|(_, c)| c.at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            codes.remove(&oldest);
        }
        codes.insert(
            code.clone(),
            FrameCode {
                at: now,
                seat: seat.name().to_owned(),
                challenge: challenge.to_owned(),
                person: person.clone(),
            },
        );
        Ok(code)
    }

    /// `seat` takes a frame's code with the verifier the frame kept: once,
    /// right or wrong, within [`HANDOFF_TTL`] seconds, and only when the code
    /// was made for `seat` and the verifier's [`challenge`] is the one it was
    /// made for. Another seat's try leaves the code as it is. The answer is a
    /// new frame session of the same person.
    pub fn frame_take(
        &self,
        seat: Seat<'_>,
        code: &str,
        verifier: &str,
        now: i64,
    ) -> Option<String> {
        let c = {
            let mut codes = lock(&self.frame_codes);
            codes.get(code).filter(|c| c.seat == seat.name())?;
            codes.remove(code)?
        };
        if now - c.at > HANDOFF_TTL || !answers(verifier, &c.challenge) {
            return None;
        }
        let id = self.ids.next_id().ok()?;
        let mut frames = lock(&self.frames);
        frames.retain(|_, f| now - f.last <= IDLE);
        frames.insert(
            id.clone(),
            Frame {
                seat: seat.name().to_owned(),
                person: c.person,
                last: now,
            },
        );
        Some(id)
    }

    /// The person a frame session of `seat` belongs to, if it is live; a
    /// live session's clock starts again.
    pub fn frame_person(&self, seat: Seat<'_>, id: &str, now: i64) -> Option<Person> {
        let mut frames = lock(&self.frames);
        let f = frames.get_mut(id).filter(|f| f.seat == seat.name())?;
        if now - f.last > IDLE {
            frames.remove(id);
            return None;
        }
        f.last = now;
        Some(f.person.looked_up())
    }

    /// Whether a frame session is live, without starting its clock again:
    /// an open stream is not a request.
    pub fn frame_alive(&self, seat: Seat<'_>, id: &str, now: i64) -> bool {
        lock(&self.frames)
            .get(id)
            .is_some_and(|f| f.seat == seat.name() && now - f.last <= IDLE)
    }

    /// Ends one frame session of `seat`, as its program signs the person
    /// out. Whether it was there.
    pub fn frame_end(&self, seat: Seat<'_>, id: &str) -> bool {
        let mut frames = lock(&self.frames);
        if frames.get(id).is_some_and(|f| f.seat == seat.name()) {
            frames.remove(id);
            return true;
        }
        false
    }

    /// A landing session for `person` without GitHub's web flow: for a test.
    pub fn session_for(&self, person: Person, now: i64) -> Result<String, String> {
        self.open(person, None, now)
    }

    /// How many sign-ins are kept under way: for a test.
    pub fn pending(&self) -> usize {
        lock(&self.states).len()
    }
}

/// A cookie's value in a `Cookie` header.
fn cookie_of<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn is_id(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The session id in a `Cookie` header, if it holds one that could be ours.
pub fn session_of(header: &str) -> Option<&str> {
    session_named(header, COOKIE)
}

/// The session id in the cookie `name` of a `Cookie` header.
fn session_named<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    cookie_of(header, name).filter(|v| is_id(v))
}

/// The names of the session's and the nonce's cookies on the host site
/// `site`: with the `__Host-` prefix on https, where a browser keeps it to
/// that origin. Over http a browser refuses the prefix, and the settings
/// allow http only under a suffix of one label, where no other name can set
/// a cookie this one is sent (`settings::host_sites_apart`).
pub fn host_names(site: &str) -> (&'static str, &'static str) {
    if site.starts_with("https://") {
        (HOST_COOKIE, HOST_NONCE)
    } else {
        (COOKIE, NONCE)
    }
}

/// [`set_cookie`] on a host site: at `Path=/`, host-only and `Secure` on
/// https, as the `__Host-` prefix asks.
pub fn host_site_cookie(site: &str, id: &str) -> String {
    cookie(site, &format!("{}={id}", host_names(site).0), "/", IDLE)
}

/// [`clear_cookie`] on a host site.
pub fn clear_host_site_cookie(site: &str) -> String {
    cookie(site, &format!("{}=", host_names(site).0), "/", 0)
}

/// [`nonce_cookie`] on a host site. At `Path=/`, as the prefix asks.
pub fn host_site_nonce_cookie(site: &str, nonce: &str) -> String {
    cookie(
        site,
        &format!("{}={nonce}", host_names(site).1),
        "/",
        STATE_TTL,
    )
}

/// [`clear_nonce`] on a host site.
pub fn clear_host_site_nonce(site: &str) -> String {
    cookie(site, &format!("{}=", host_names(site).1), "/", 0)
}

/// The `Set-Cookie` value of a new session on `site`: host-only, so it goes
/// to that site alone; `Secure` when the site is https.
pub fn set_cookie(site: &str, id: &str) -> String {
    cookie(site, &format!("{COOKIE}={id}"), "/", IDLE)
}

/// The `Set-Cookie` value that forgets the session in the browser.
pub fn clear_cookie(site: &str) -> String {
    cookie(site, &format!("{COOKIE}="), "/", 0)
}

/// The `Set-Cookie` value of a sign-in's nonce, sent back with GitHub's
/// answer only.
pub fn nonce_cookie(site: &str, nonce: &str) -> String {
    cookie(site, &format!("{NONCE}={nonce}"), "/auth", STATE_TTL)
}

/// The `Set-Cookie` value that forgets the nonce once it is used.
pub fn clear_nonce(site: &str) -> String {
    cookie(site, &format!("{NONCE}="), "/auth", 0)
}

fn cookie(site: &str, pair: &str, path: &str, max_age: i64) -> String {
    let mut c = format!("{pair}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={max_age}");
    if site.starts_with("https://") {
        c.push_str("; Secure");
    }
    c
}

/// Whether a POST's `Origin` header is the site's own. A browser sends one
/// with every POST; none, or another site's, is refused.
pub fn same_origin(origin_header: Option<&str>, site: &str) -> bool {
    origin_header.is_some_and(|o| o.trim_end_matches('/') == site.trim_end_matches('/'))
}

/// The path a sign-in link carries: a path on the site the person was on.
/// Anything else is the site's front page, so no link can send a person
/// signing in to another site.
pub fn back_of(path: Option<&str>) -> String {
    let ok = |p: &&str| {
        p.starts_with('/')
            && !p.starts_with("//")
            && p.len() <= 512
            && p.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
    };
    path.filter(ok).unwrap_or("/").to_owned()
}

/// Whether a request for `path` wants data, which answers 401 without a
/// session, rather than a page, which answers with the sign-in page.
pub fn wants_data(path: &str) -> bool {
    path.starts_with("/api/")
        || path.ends_with(".json")
        || path == "/live"
        || path.ends_with("/live")
}

/// `s` as a URL query value.
pub fn form(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A query value back from the URL form.
pub fn unform(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        match b {
            b'%' => {
                let hi = (bytes.next()? as char).to_digit(16)?;
                let lo = (bytes.next()? as char).to_digit(16)?;
                out.push((hi * 16 + lo) as u8);
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
    }
    String::from_utf8(out).ok()
}

/// What a frame's verifier must be (RFC 7636, 4.1): 43 to 128 of its
/// unreserved characters, so it holds at least 256 bits a guess must find.
fn is_verifier(v: &str) -> bool {
    (43..=128).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// The challenge of a verifier: its SHA-256 in base64url, unpadded, as
/// PKCE's S256 makes it.
pub fn challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Whether `verifier` is one, and the one `asked` is the [`challenge`] of.
pub fn answers(verifier: &str, asked: &str) -> bool {
    is_verifier(verifier) && same(challenge(verifier).as_bytes(), asked.as_bytes())
}

/// Whether `v` could be a challenge: 32 bytes in base64url, unpadded.
pub fn is_challenge(v: &str) -> bool {
    v.len() == 43
        && base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(v)
            .is_ok_and(|b| b.len() == 32)
}

/// What a program's access tells the routes it shares with the workshop.
pub trait Served: Send + Sync {
    /// Whether the program is on for `factory`.
    fn serves(&self, factory: &str) -> bool;
    /// The sentence that says it is not.
    fn not_on(&self) -> &'static str;
}
