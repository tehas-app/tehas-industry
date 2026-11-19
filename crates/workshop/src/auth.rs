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
//! their own, `<factory><host_label>.<suffix>` (spec
//! `docs/specs/2026-11-08-host-bridge.md`, "The host site"), a sibling of
//! the factory's site and not a name under it. Its cookie is at `Path=/`,
//! with the `__Host-` prefix on https, and the same hand-off fills it at its
//! `/auth/take`. A factory's own site, `<factory>.<suffix>`, holds no
//! session at all: a script of the factory's could read it there (#816).
//!
//! The ticket wizard is shown in a frame on each factory's dashboard, on a
//! name of its own, where neither site's cookie reaches (spec
//! `2026-11-06-ticket-wizard.md`, "Sign-in inside a frame"). The frame opens
//! the landing site's `/auth/frame` in a pop-up with the challenge of a
//! verifier it made and keeps, as PKCE does. The pop-up, signed in, hands
//! the frame a one-use code by `postMessage` to the wizard's origin alone.
//! The wizard trades the code and the verifier for a frame session, which
//! the frame sends as a header, never as a cookie. A frame session lives in
//! memory beside the others and ends when its person signs out.
//!
//! Obeya signs in the same way, through its own origin and key (tehas-obeya's
//! spec `2026-11-18-obeya.md`, "Sign-in"). Each code and frame session
//! belongs to the program it was made for, its [`Seat`], and only that
//! program's routes take it.
//!
//! The rules about cookies, states and where a person may be sent back to
//! are pure, here, so they are tested without a browser.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex};

use base64::Engine;
use sha2::{Digest, Sha256};
use web_kit::{random_id, same};

use crate::github::Gh;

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
/// How long a terminal's sign-in waits for a person to approve it, and then
/// for the terminal to take its session, in seconds.
pub const TERMINAL_TTL: i64 = 600;
/// The most terminal sign-ins kept waiting at once. A full table drops its
/// oldest, as [`STATES_MAX`] does.
pub const TERMINAL_ASKS_MAX: usize = 64;
/// The letters a terminal's code is made of: no 0, 1, I or O, which read
/// alike.
const CODE_LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// A signed-in person: their GitHub login and their user token, which the
/// pages write to GitHub with.
#[derive(Clone)]
pub struct Person {
    pub login: String,
    token: String,
}

impl Person {
    pub fn new(login: String, token: String) -> Person {
        Person { login, token }
    }

    /// The person's GitHub token, for a write made as them.
    pub fn token(&self) -> &str {
        &self.token
    }
}

// The token is left out, so a log line of a Person never holds it.
impl fmt::Debug for Person {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Person")
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

/// The App's side of the web flow, from the settings and the secrets.
pub struct Oauth {
    pub client_id: String,
    pub client_secret: String,
    /// Where people sign in: `https://github.com`, or a test's fake.
    pub web: String,
    /// The landing site's origin as a browser reaches it (`[workshop] url`).
    /// The chat's site is the same with `chat` for `industry`.
    pub origin: String,
}

impl Oauth {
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

// The secret is left out (rule 5).
impl fmt::Debug for Oauth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Oauth")
            .field("client_id", &self.client_id)
            .field("web", &self.web)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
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

/// The program a frame's code and session are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    Wizard,
    Obeya,
}

/// A code handed to a program's frame, until the program takes it.
struct FrameCode {
    at: i64,
    seat: Seat,
    challenge: String,
    person: Person,
}

/// A session a program's frame holds, sent as a header.
struct Frame {
    seat: Seat,
    person: Person,
    last: i64,
}

/// A terminal's sign-in (spec `docs/specs/2026-11-11-terminal-chat.md`):
/// waiting for a person to approve its code, then for the terminal to take
/// the session the approval opened.
struct TerminalAsk {
    at: i64,
    code: String,
    approved: Option<String>,
}

/// A session a terminal holds, sent as a bearer token. It belongs to the
/// family of the browser session that approved it, so signing out there
/// ends it too.
struct Terminal {
    person: Person,
    last: i64,
    family: String,
}

/// What a terminal hears when it asks after its sign-in.
#[derive(Debug, PartialEq, Eq)]
pub enum TerminalPoll {
    /// No one approved the code yet.
    Waiting,
    /// Approved: the terminal's session token, handed out once.
    Ready(String),
    /// Unknown, taken already, or too old.
    Gone,
}

/// The sign-ins under way and the sessions, in memory.
pub struct Auth {
    pub oauth: Oauth,
    gh: Arc<Gh>,
    states: Mutex<HashMap<String, Pending>>,
    sessions: Mutex<HashMap<String, Kept>>,
    handoffs: Mutex<HashMap<String, Handoff>>,
    frame_codes: Mutex<HashMap<String, FrameCode>>,
    frames: Mutex<HashMap<String, Frame>>,
    terminal_asks: Mutex<HashMap<String, TerminalAsk>>,
    terminals: Mutex<HashMap<String, Terminal>>,
    /// `[workshop] terminal_chat`: whether a terminal may sign in at all.
    terminals_on: bool,
    /// The factories of `[workshop]`, whose sites may ask for a hand-off.
    factories: BTreeSet<String>,
    /// `[workshop] host_label`: with it, each factory's ticket pages are on
    /// its host site, and its factory site holds no session.
    host_label: Option<String>,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Auth")
            .field("oauth", &self.oauth)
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

impl Auth {
    pub fn new(oauth: Oauth, gh: Arc<Gh>) -> Auth {
        Auth {
            oauth,
            gh,
            states: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            handoffs: Mutex::new(HashMap::new()),
            frame_codes: Mutex::new(HashMap::new()),
            frames: Mutex::new(HashMap::new()),
            terminal_asks: Mutex::new(HashMap::new()),
            terminals: Mutex::new(HashMap::new()),
            terminals_on: false,
            factories: BTreeSet::new(),
            host_label: None,
        }
    }

    /// The same sign-in, with each factory's ticket pages on its host site,
    /// `<factory><label>.<suffix>`, when `label` is given (`[workshop]
    /// host_label`, which the settings check).
    pub fn with_host_label(mut self, label: Option<String>) -> Auth {
        self.host_label = label;
        self
    }

    /// The same sign-in, with terminals allowed to sign in when `on`
    /// (`[workshop] terminal_chat`, experimental, off by default).
    pub fn with_terminals(mut self, on: bool) -> Auth {
        self.terminals_on = on;
        self
    }

    /// Whether a terminal may sign in and chat about tickets.
    pub fn terminals(&self) -> bool {
        self.terminals_on
    }

    /// The origin of `factory`'s host site, when there are host sites and it
    /// is a factory of `[workshop]`.
    pub fn host_site(&self, factory: &str) -> Option<String> {
        let label = self.host_label.as_deref()?;
        if !self.factories.contains(factory) {
            return None;
        }
        settings::host_origin(&self.oauth.site(false), factory, label)
    }

    /// The factory whose host site's first label is `first`, if any.
    pub fn host_factory(&self, first: &str) -> Option<&str> {
        let f = first.strip_suffix(self.host_label.as_deref()?)?;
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
        settings::dashboard_origin(&self.oauth.site(false), factory)
    }

    /// Where a site that may ask for a hand-off takes its code: the chat
    /// site's or a host site's `/auth/take`. None for any other origin, a
    /// factory's own site among them, which holds no session.
    fn take_path(&self, site: &str) -> Option<&'static str> {
        (site == self.oauth.site(true) || self.is_host_site(site)).then_some("/auth/take")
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
        kept.last = now;
        Some(kept.person.clone())
    }

    /// GitHub's sign-in for someone on `site` who will come back to `path`
    /// there. The state and the nonce are random; the state goes to GitHub,
    /// the nonce only to this browser.
    pub fn start(&self, site: &str, path: &str, now: i64) -> Result<Started, String> {
        let (state, nonce) = self.pend(site, path, now)?;
        Ok(Started {
            url: authorize_url(&self.oauth, site, &state),
            nonce,
        })
    }

    /// A sign-in under way on `site`, back to `path`: its state and nonce.
    fn pend(&self, site: &str, path: &str, now: i64) -> Result<(String, String), String> {
        let state = random_id()?;
        let nonce = random_id()?;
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
            url: format!("{}/auth/pass?state={state}", self.oauth.site(false)),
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
        let code = random_id()?;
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

    /// A session for `person`, whose token was had some other way than this
    /// server's web flow, as a test has it: what `finish` opens once GitHub
    /// answered. Returns the session id the cookie carries.
    pub fn open_session(&self, person: Person, now: i64) -> Result<String, String> {
        self.open(person, None, now)
    }

    /// A new session for `person`, of `family` or a family of its own.
    fn open(&self, person: Person, family: Option<String>, now: i64) -> Result<String, String> {
        let id = random_id()?;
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
    /// browser must hold its nonce. The code is exchanged for the person's
    /// token, and a session opened. Returns the session id and the path to
    /// go back to.
    pub async fn finish(
        &self,
        site: &str,
        code: &str,
        state: &str,
        cookie_header: Option<&str>,
        now: i64,
    ) -> Result<(String, String), String> {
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
            return Err("GitHub's answer holds no code".into());
        }
        let token = self
            .gh
            .user_token(
                &self.oauth.web,
                &self.oauth.client_id,
                &self.oauth.client_secret,
                code,
            )
            .await?;
        let login = self.gh.user_login(&token).await?;
        let id = self.open(Person::new(login, token), None, now)?;
        Ok((id, pending.path))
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
        lock(&self.terminals).retain(|_, t| t.family != family);
        self.end_frames(&login);
    }

    /// Ends every session of `login`: GitHub no longer takes its token, so
    /// the next sign-in has to go through GitHub again.
    pub fn end_login(&self, login: &str) {
        lock(&self.sessions).retain(|_, k| !k.person.login.eq_ignore_ascii_case(login));
        lock(&self.terminals).retain(|_, t| !t.person.login.eq_ignore_ascii_case(login));
        self.end_frames(login);
    }

    /// Ends `login`'s frame sessions and the frame codes made for it.
    fn end_frames(&self, login: &str) {
        lock(&self.frame_codes).retain(|_, c| !c.person.login.eq_ignore_ascii_case(login));
        lock(&self.frames).retain(|_, f| !f.person.login.eq_ignore_ascii_case(login));
    }

    /// A one-use code for `seat`'s frame, for `person`, bound to the
    /// `challenge` the frame sent: good for [`HANDOFF_TTL`] seconds.
    pub fn frame_code(
        &self,
        seat: Seat,
        person: &Person,
        challenge: &str,
        now: i64,
    ) -> Result<String, String> {
        let code = random_id()?;
        let mut codes = lock(&self.frame_codes);
        codes.retain(|_, c| now - c.at <= HANDOFF_TTL);
        while codes.len() >= STATES_MAX {
            let Some(oldest) = codes
                .iter()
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
                seat,
                challenge: challenge.to_owned(),
                person: person.clone(),
            },
        );
        Ok(code)
    }

    /// `seat` takes a frame's code with the verifier the frame kept: once,
    /// right or wrong, within [`HANDOFF_TTL`] seconds, and only when the code
    /// was made for `seat` and the verifier's [`challenge`] is the one it was
    /// made for. The answer is a new frame session of the same person.
    pub fn frame_take(&self, seat: Seat, code: &str, verifier: &str, now: i64) -> Option<String> {
        let c = lock(&self.frame_codes).remove(code)?;
        if c.seat != seat
            || now - c.at > HANDOFF_TTL
            || !is_verifier(verifier)
            || !same(challenge(verifier).as_bytes(), c.challenge.as_bytes())
        {
            return None;
        }
        let id = random_id().ok()?;
        let mut frames = lock(&self.frames);
        frames.retain(|_, f| now - f.last <= IDLE);
        frames.insert(
            id.clone(),
            Frame {
                seat,
                person: c.person,
                last: now,
            },
        );
        Some(id)
    }

    /// The person a frame session of `seat` belongs to, if it is live; a
    /// live session's clock starts again.
    pub fn frame_person(&self, seat: Seat, id: &str, now: i64) -> Option<Person> {
        let mut frames = lock(&self.frames);
        let f = frames.get_mut(id).filter(|f| f.seat == seat)?;
        if now - f.last > IDLE {
            frames.remove(id);
            return None;
        }
        f.last = now;
        Some(f.person.clone())
    }

    /// Whether a frame session is live, without starting its clock again:
    /// an open stream is not a request.
    pub fn frame_alive(&self, seat: Seat, id: &str, now: i64) -> bool {
        lock(&self.frames)
            .get(id)
            .is_some_and(|f| f.seat == seat && now - f.last <= IDLE)
    }

    /// Ends one frame session of `seat`, as its program signs the person
    /// out. Whether it was there.
    pub fn frame_end(&self, seat: Seat, id: &str) -> bool {
        let mut frames = lock(&self.frames);
        if frames.get(id).is_some_and(|f| f.seat == seat) {
            frames.remove(id);
            return true;
        }
        false
    }

    /// Starts a terminal's sign-in: a secret id the terminal asks after,
    /// and a short code the person sees in the terminal and on the page
    /// that approves it. None while terminals are off.
    pub fn terminal_start(&self, now: i64) -> Result<Option<(String, String)>, String> {
        if !self.terminals_on {
            return Ok(None);
        }
        let id = random_id()?;
        let code = terminal_code(&web_kit::random::<8>()?);
        let mut asks = lock(&self.terminal_asks);
        asks.retain(|_, a| now - a.at <= TERMINAL_TTL);
        while asks.len() >= TERMINAL_ASKS_MAX {
            let Some(oldest) = asks
                .iter()
                .min_by_key(|(_, a)| a.at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            asks.remove(&oldest);
        }
        asks.insert(
            id.clone(),
            TerminalAsk {
                at: now,
                code: code.clone(),
                approved: None,
            },
        );
        Ok(Some((id, code)))
    }

    /// The person signed in on `site` with `cookie_header` approves the
    /// terminal sign-in `code` names: the terminal gets a session of their
    /// own, of the same family as theirs. Refused when terminals are off,
    /// when the cookie names no live session, or when the code waits for
    /// nothing.
    pub fn terminal_approve(
        &self,
        site: &str,
        cookie_header: Option<&str>,
        code: &str,
        now: i64,
    ) -> Result<Person, &'static str> {
        const GONE: &str = "That code is not one a terminal is waiting with, or it is too old. Run tehas chat again.";
        if !self.terminals_on {
            return Err("Terminals may not sign in here.");
        }
        let name = self.names(site).0;
        let person = self
            .person_named(name, cookie_header, now)
            .ok_or("Sign in first.")?;
        let family = cookie_header
            .and_then(|h| session_named(h, name))
            .and_then(|id| lock(&self.sessions).get(id).map(|k| k.family.clone()))
            .ok_or("Sign in first.")?;
        let code = normal_code(code);
        let mut asks = lock(&self.terminal_asks);
        let ask = asks
            .values_mut()
            .find(|a| a.approved.is_none() && same(a.code.as_bytes(), code.as_bytes()))
            .filter(|a| now - a.at <= TERMINAL_TTL)
            .ok_or(GONE)?;
        let id = random_id().map_err(|_| "The system random source failed.")?;
        let mut terminals = lock(&self.terminals);
        terminals.retain(|_, t| now - t.last <= IDLE);
        terminals.insert(
            id.clone(),
            Terminal {
                person: person.clone(),
                last: now,
                family,
            },
        );
        ask.approved = Some(id);
        Ok(person)
    }

    /// What the terminal that started the sign-in `id` hears: the session,
    /// once, after approval.
    pub fn terminal_poll(&self, id: &str, now: i64) -> TerminalPoll {
        let mut asks = lock(&self.terminal_asks);
        let Some(ask) = asks.get(id) else {
            return TerminalPoll::Gone;
        };
        if now - ask.at > TERMINAL_TTL {
            asks.remove(id);
            return TerminalPoll::Gone;
        }
        if ask.approved.is_none() {
            return TerminalPoll::Waiting;
        }
        match asks.remove(id).and_then(|a| a.approved) {
            Some(token) => TerminalPoll::Ready(token),
            None => TerminalPoll::Gone,
        }
    }

    /// The person a terminal's `Authorization: Bearer` header names, if its
    /// session is live; a live session's clock starts again. A browser's
    /// session id is no bearer token, nor the other way round.
    pub fn terminal_person(&self, authorization: Option<&str>, now: i64) -> Option<Person> {
        if !self.terminals_on {
            return None;
        }
        let token = authorization?.strip_prefix("Bearer ")?.trim();
        let mut terminals = lock(&self.terminals);
        let t = terminals.get_mut(token)?;
        if now - t.last > IDLE {
            terminals.remove(token);
            return None;
        }
        t.last = now;
        Some(t.person.clone())
    }

    /// GitHub, for the calls made as a signed-in person.
    pub fn gh(&self) -> &Gh {
        &self.gh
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

/// A terminal's code from 8 random bytes: `XXXX-XXXX` of [`CODE_LETTERS`],
/// 40 bits, which a person reads off one screen and finds on another.
pub fn terminal_code(bytes: &[u8; 8]) -> String {
    let letters: String = bytes
        .iter()
        .map(|b| char::from(CODE_LETTERS[usize::from(b % 32)]))
        .collect();
    format!("{}-{}", &letters[..4], &letters[4..])
}

/// A code as a person may type it: in any case, with or without the dash
/// and spaces.
fn normal_code(code: &str) -> String {
    let plain: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if plain.len() == 8 {
        format!("{}-{}", &plain[..4], &plain[4..])
    } else {
        plain
    }
}

/// GitHub's authorize URL for `state`, coming back to `site`.
pub fn authorize_url(oauth: &Oauth, site: &str, state: &str) -> String {
    format!(
        "{}/login/oauth/authorize?client_id={}&redirect_uri={}&state={state}&allow_signup=false",
        oauth.web.trim_end_matches('/'),
        form(&oauth.client_id),
        form(&callback(site)),
    )
}

/// Where GitHub sends a person back to on `site`.
pub fn callback(site: &str) -> String {
    format!("{}/auth/callback", site.trim_end_matches('/'))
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

/// Whether `v` could be a challenge: 32 bytes in base64url, unpadded.
pub fn is_challenge(v: &str) -> bool {
    v.len() == 43
        && base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(v)
            .is_ok_and(|b| b.len() == 32)
}

/// What a program's access tells the routes both programs share.
pub trait Served: Send + Sync {
    /// Whether the program is on for `factory`.
    fn serves(&self, factory: &str) -> bool;
    /// The sentence that says it is not.
    fn not_on(&self) -> &'static str;
}

/// What lets the wizard's service call the workshop's `/wizard/` routes, and the
/// one origin the frame's code may be posted to.
pub struct WizardAccess {
    /// `[wizard] url`.
    pub origin: String,
    key: String,
    /// The factories whose dashboard shows the wizard. None given, none
    /// served: a factory not named here is not filed to.
    on: BTreeSet<String>,
}

impl WizardAccess {
    pub fn new(origin: String, key: String) -> WizardAccess {
        WizardAccess {
            origin,
            key,
            on: BTreeSet::new(),
        }
    }

    /// The same access for these factories.
    pub fn with_factories(mut self, on: impl IntoIterator<Item = String>) -> WizardAccess {
        self.on = on.into_iter().collect();
        self
    }

    /// The factories the wizard is on for, as this run of the workshop read
    /// them when it started.
    pub fn served(&self) -> impl Iterator<Item = &str> {
        self.on.iter().map(String::as_str)
    }

    /// Whether the wizard is on for `factory`.
    pub fn serves(&self, factory: &str) -> bool {
        self.on.contains(factory)
    }

    /// Whether an `X-Industry-Wizard` header holds the wizard's key.
    pub fn admits(&self, header: Option<&str>) -> bool {
        !self.key.is_empty() && header.is_some_and(|h| same(h.as_bytes(), self.key.as_bytes()))
    }
}

impl Served for WizardAccess {
    fn serves(&self, factory: &str) -> bool {
        WizardAccess::serves(self, factory)
    }
    fn not_on(&self) -> &'static str {
        "the wizard is not on for that factory"
    }
}

// The key is left out (rule 5).
impl fmt::Debug for WizardAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WizardAccess")
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

/// What lets Obeya call the workshop's `/obeya/` routes, and the one origin
/// besides the wizard's that a frame's code may be posted to.
pub struct ObeyaAccess {
    /// `[obeya] url`.
    pub origin: String,
    key: String,
    /// The factories Obeya is on for. None given, none served.
    on: BTreeSet<String>,
    /// Where the workshop asks Obeya itself: its fixed address on the
    /// bridge and `[obeya] listen`'s port. None given, nothing is asked.
    door: Option<std::net::SocketAddr>,
}

impl ObeyaAccess {
    pub fn new(origin: String, key: String) -> ObeyaAccess {
        ObeyaAccess {
            origin,
            key,
            on: BTreeSet::new(),
            door: None,
        }
    }

    /// The same access, asking Obeya at `door` on the host's bridge.
    pub fn with_door(mut self, door: std::net::SocketAddr) -> ObeyaAccess {
        self.door = Some(door);
        self
    }

    /// Where the workshop asks Obeya itself, if it was told.
    pub fn door(&self) -> Option<std::net::SocketAddr> {
        self.door
    }

    /// The `Host` an ask of Obeya at its door names: `[obeya] url`'s
    /// authority, the name Obeya is served under.
    pub fn authority(&self) -> &str {
        let rest = self
            .origin
            .split_once("://")
            .map_or(self.origin.as_str(), |(_, r)| r);
        rest.split('/').next().unwrap_or(rest)
    }

    /// The same access for these factories.
    pub fn with_factories(mut self, on: impl IntoIterator<Item = String>) -> ObeyaAccess {
        self.on = on.into_iter().collect();
        self
    }

    /// The factories Obeya is on for, as this run of the workshop read them
    /// when it started.
    pub fn served(&self) -> impl Iterator<Item = &str> {
        self.on.iter().map(String::as_str)
    }

    /// Whether Obeya is on for `factory`.
    pub fn serves(&self, factory: &str) -> bool {
        self.on.contains(factory)
    }

    /// Whether an `X-Industry-Obeya` header holds Obeya's key.
    pub fn admits(&self, header: Option<&str>) -> bool {
        !self.key.is_empty() && header.is_some_and(|h| same(h.as_bytes(), self.key.as_bytes()))
    }

    /// The key, for the workshop's own asks of Obeya: its bridge fragment.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }
}

impl Served for ObeyaAccess {
    fn serves(&self, factory: &str) -> bool {
        ObeyaAccess::serves(self, factory)
    }
    fn not_on(&self) -> &'static str {
        "Obeya is not on for that factory"
    }
}

// The key is left out (rule 5).
impl fmt::Debug for ObeyaAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObeyaAccess")
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}
