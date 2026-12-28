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
//! the others and ends when its person signs out or its token's time is
//! over. Each code and frame session belongs to the program it was made
//! for, its [`Seat`], and only that program's routes take it.
//!
//! The rules about cookies, states and where a person may be sent back to
//! are pure, here, so they are tested without a browser. GitHub's side of
//! the web flow, its sign-in page and the code's exchange, is the caller's:
//! [`Auth::start`] takes the link the caller made for a state, and
//! [`Auth::finish`] hands back the checked code for the caller to trade
//! (the workshop does both through tehas's identity port, I4 slice 20a), so
//! this crate holds no GitHub client and no forge settings.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine;
use redact::Secret;
use settings::secrets::{random_id, same};
use sha2::{Digest, Sha256};

use crate::Caller;
use crate::ends::Ends;
pub use site::callback;

/// The cookie that holds a session id.
pub const COOKIE: &str = "industry_session";
/// The cookie that ties a sign-in to the browser that started it, so no one
/// can hand a person a callback that signs them in as someone else.
pub const NONCE: &str = "industry_signin";
/// [`COOKIE`] on https. A browser takes a `__Host-` cookie only from that
/// origin itself, over https, at `Path=/` and with no `Domain`, so no other
/// name under the suffix can set one the site reads.
pub const HOST_COOKIE: &str = "__Host-industry_session";
/// [`NONCE`] on https, for the same reason.
pub const HOST_NONCE: &str = "__Host-industry_signin";
/// How long a sign-in may take, from the button to GitHub's answer, in seconds.
pub const STATE_TTL: i64 = 600;
/// How long the chat has to take a code the landing site handed it, in seconds.
pub const HANDOFF_TTL: i64 = 60;
/// How long a session lives without a request, in seconds.
pub const IDLE: i64 = 12 * 3600;
/// The most sign-ins kept under way at once. A full table drops the oldest
/// of the address that holds the most of them, so no one address takes the
/// room of the others; where no address holds more than [`STATES_FEW`], or
/// more than the starts without one, it drops the oldest of all.
pub const STATES_MAX: usize = 1024;
/// As many as people at one address begin in the ordinary way: each site
/// asks for one of its own, and each open page may.
const STATES_FEW: usize = 16;
/// The most sign-ins whose codes are traded at once. Each is a connection to
/// the adapter host of the home row, which takes 16 callers at once: this is
/// half of them, so the other half is left to the rest of the workshop.
pub const TRADES_MAX: usize = 8;
/// The most of them for one address.
pub const TRADES_EACH: usize = 3;
/// The most frame sessions of one account: past it the one used longest ago
/// goes.
const FRAMES_EACH: usize = 32;
/// A refusal this many seconds before a token's known end is that end. It is
/// known from the seconds the code host gave the token, by this host's clock,
/// so the two differ by the answer's way and by what a clock drifts.
const OWN_END: i64 = 5 * 60;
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
    /// opened. Its sessions on each site and its frames have the same.
    nth: u64,
    /// The last sign-in there was when this was looked up; every one there is,
    /// where it was not.
    seen: u64,
}

/// How many sign-ins were opened in this run, with each time that some were
/// ended. Sessions are in memory only, so both begin anew with the process.
pub(crate) static SIGN_INS: AtomicU64 = AtomicU64::new(0);

/// [`Person::counted_as`], of a login and the number of its account; the
/// number is empty where it is not known.
pub fn counted_as(login: &str, account: &str) -> String {
    match account {
        "" => format!("login {}", login.to_ascii_lowercase()),
        number => format!("account {number}"),
    }
}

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
    /// does this right before, so that [`Auth::end_sign_in`] knows when the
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

    /// How many sign-ins there were when this was looked up.
    pub(crate) fn seen(&self) -> u64 {
        self.seen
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

    /// Whether this is a sign-in of `who`: of their account, by its number.
    /// Where the number of `who` is not known, their login says it.
    pub fn is(&self, who: &Person) -> bool {
        match who.account() {
            "" => self.login.eq_ignore_ascii_case(&who.login),
            number => self.account == number,
        }
    }

    /// The text by which shares and limits are counted for this person: one for
    /// all the sign-ins of their account, by its number, whatever its login is,
    /// and by the login, in lower case, where the number is not known. The word
    /// before it keeps the two apart: a login may be all digits.
    pub fn counted_as(&self) -> String {
        counted_as(&self.login, self.account())
    }

    /// Whether a refusal of the token now is its end, which says nothing of the
    /// person's other sign-ins: it has come, or does within [`OWN_END`].
    pub fn runs_out(&self, now: i64) -> bool {
        self.ends.saturating_sub(now) <= OWN_END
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
    from: Option<Caller>,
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
    /// The site a hand-off opened it for; None is a sign-in's own.
    site: Option<String>,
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
    /// The sign-ins that ended lately, by their key. It is locked before the
    /// sessions and the frames, never after them.
    ended: Mutex<Ends>,
    /// The codes being traded now, each by whom it is traded for.
    trades: Arc<Mutex<Vec<Option<Caller>>>>,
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
    fn next_id(&self) -> Result<String, NoId>;
}

/// The source gave no id, and why. What asked for one stops, and keeps
/// nothing under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoId(pub String);

impl std::fmt::Display for NoId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The system's source, what [`Auth::new`] gives the rules. The only one
/// production uses.
struct SystemIds;

impl IdSource for SystemIds {
    fn next_id(&self) -> Result<String, NoId> {
        random_id().map_err(NoId)
    }
}

/// One of the [`TRADES_MAX`] places, given back when it is dropped, however
/// the trade ends.
#[derive(Debug)]
pub struct Trade {
    trades: Arc<Mutex<Vec<Option<Caller>>>>,
    from: Option<Caller>,
}

impl Drop for Trade {
    fn drop(&mut self) {
        let mut trades = lock(&self.trades);
        if let Some(i) = trades.iter().position(|t| *t == self.from) {
            trades.swap_remove(i);
        }
    }
}

impl Auth {
    /// A place to trade a code in for `from`, or None when each is taken or
    /// `from` has its [`TRADES_EACH`]. A caller without an address has no
    /// share to keep to.
    pub fn trade(&self, from: Option<Caller>) -> Option<Trade> {
        let mut trades = lock(&self.trades);
        let its = trades.iter().filter(|t| **t == from).count();
        if trades.len() >= TRADES_MAX || (from.is_some() && its >= TRADES_EACH) {
            return None;
        }
        trades.push(from);
        Some(Trade {
            trades: Arc::clone(&self.trades),
            from,
        })
    }

    pub fn new(sites: Sites) -> Auth {
        Auth {
            sites,
            states: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            handoffs: Mutex::new(HashMap::new()),
            frame_codes: Mutex::new(HashMap::new()),
            frames: Mutex::new(HashMap::new()),
            ended: Mutex::default(),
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

    /// The person a request's `Cookie` header names on the landing site or
    /// the chat's, if their session is live; a live session's clock starts
    /// again.
    pub fn person(&self, cookie_header: Option<&str>, now: i64) -> Option<Person> {
        self.person_at(&self.sites.site(false), cookie_header, now)
    }

    /// [`Auth::person`] on `site`, by the cookie of its session's name: on
    /// https the `__Host-` one alone.
    pub fn person_at(&self, site: &str, cookie_header: Option<&str>, now: i64) -> Option<Person> {
        self.person_named(cookie_names(site).0, cookie_header, now)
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
            // The token ran out in the middle of the person's day, and none
            // is renewed: this sign-in goes, on each site, and they see the
            // sign-in page again. Another browser's has its own token.
            let person = kept.person.clone();
            drop(sessions);
            self.end_sign_in(&person, now);
            return None;
        }
        kept.last = now;
        Some(kept.person.looked_up())
    }

    /// Whether the session a `Cookie` header names on `site` is live. Only a
    /// look: the session's clock goes on as it was.
    pub fn alive(&self, site: &str, cookie_header: &str, now: i64) -> bool {
        session_named(cookie_header, cookie_names(site).0).is_some_and(|id| {
            lock(&self.sessions)
                .get(id)
                .is_some_and(|k| now - k.last <= IDLE && !k.person.ended(now))
        })
    }

    /// The person of the session or frame made with `key`, the session's
    /// own random word: the door the workshop's lender lends through. A
    /// token that reached its kept end lends nothing and ends its sign-in
    /// on the way out, so a press after the end answers the one sentence.
    pub fn person_by_key(&self, key: &str, now: i64) -> Option<Person> {
        let Some(found) = self.holder(key) else {
            lock(&self.ended).lent_nothing(key);
            return None;
        };
        if found.ended(now) {
            self.end_sign_in(&found, now);
            return None;
        }
        Some(found)
    }

    /// Whether the sign-in with `key` has not ended. It lends nothing, so unlike
    /// [`Auth::person_by_key`] it counts as no question of the code host.
    pub fn is_there(&self, key: &str, now: i64) -> bool {
        self.holder(key).is_some_and(|p| !p.ended(now))
    }

    /// The person of the live session or frame made with `key`.
    fn holder(&self, key: &str) -> Option<Person> {
        let session = lock(&self.sessions)
            .values()
            .find(|k| k.person.key() == key)
            .map(|k| k.person.looked_up());
        session.or_else(|| {
            lock(&self.frames)
                .values()
                .find(|f| f.person.key() == key)
                .map(|f| f.person.looked_up())
        })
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
        from: Option<Caller>,
        link: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Started, String> {
        let (state, nonce) = self.pend(site, path, now, from)?;
        let url = link(&state).inspect_err(|_| {
            lock(&self.states).remove(&state);
        })?;
        Ok(Started { url, nonce })
    }

    /// A sign-in of `from` under way on `site`, back to `path`: its state
    /// and nonce.
    fn pend(
        &self,
        site: &str,
        path: &str,
        now: i64,
        from: Option<Caller>,
    ) -> Result<(String, String), String> {
        let state = self.ids.next_id().map_err(|e| e.to_string())?;
        let nonce = self.ids.next_id().map_err(|e| e.to_string())?;
        let mut states = lock(&self.states);
        states.retain(|_, p| now - p.at <= STATE_TTL);
        while states.len() >= STATES_MAX {
            let Some(oldest) = one_to_drop(&states) else {
                break;
            };
            states.remove(&oldest);
        }
        states.insert(
            state.clone(),
            Pending {
                at: now,
                from,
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
    pub fn ask(
        &self,
        site: &str,
        path: &str,
        now: i64,
        from: Option<Caller>,
    ) -> Result<Started, String> {
        if self.take_path(site).is_none() {
            return Err(format!("{site} may not ask for a hand-off"));
        }
        let (state, nonce) = self.pend(site, path, now, from)?;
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
        let name = cookie_names(&self.sites.site(false)).0;
        let Some(id) = cookie_header.and_then(|h| session_named(h, name)) else {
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
        let code = self.ids.next_id().map_err(|e| e.to_string())?;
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
    /// hand-off it asked for, while the sign-in it was handed from lives.
    /// Opens that site's session, of the same family as the landing one and
    /// in place of the one the site had of it. A session of another sign-in
    /// that the browser held on `site` ends with its family. Returns the
    /// session id and the path to go back to.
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
        let nonce = cookie_header.and_then(|h| cookie_of(h, cookie_names(site).1));
        if now - handoff.at > HANDOFF_TTL
            || handoff.site != site
            || nonce != Some(handoff.nonce.as_str())
        {
            return Err(refused());
        }
        let id = self.ids.next_id().map_err(|e| e.to_string())?;
        let (family, person) = (handoff.family, handoff.person.clone());
        let kept = Kept {
            person: handoff.person,
            last: now,
            family: family.clone(),
            site: Some(handoff.site),
        };
        // The look at the family and the insert are under one lock, so a
        // sign-out beside this take leaves no session of it.
        let mut sessions = lock(&self.sessions);
        if !sessions.values().any(|k| k.family == family) {
            return Err(refused());
        }
        sessions.retain(|_, k| now - k.last <= IDLE && (k.family != family || k.site != kept.site));
        sessions.insert(id.clone(), kept);
        drop(sessions);
        let name = cookie_names(site).0;
        self.end_older(name, cookie_header, &family, &person, now);
        Ok((id, handoff.path))
    }

    /// [`Auth::open_session`] on `site` for a browser that signed in there:
    /// the sign-in it held before ends, on each site.
    pub fn sign_in(
        &self,
        site: &str,
        person: Person,
        cookie_header: Option<&str>,
        now: i64,
    ) -> Result<String, String> {
        let id = self.open_session(person.clone(), now)?;
        self.end_older(cookie_names(site).0, cookie_header, &id, &person, now);
        Ok(id)
    }

    /// Ends the sign-in of the session the cookie names, unless it is
    /// `family` itself. Its person's frames end where `new` is another: the
    /// same person's open pages go on.
    fn end_older(
        &self,
        name: &str,
        cookie_header: Option<&str>,
        family: &str,
        new: &Person,
        now: i64,
    ) {
        self.ending(now, || {
            let was = self.end_family(name, cookie_header, Some(family));
            if let Some(was) = was.filter(|was| !was.is(new)) {
                self.end_frames(|p| p.is(&was));
            }
        });
    }

    /// Runs `end`, and keeps which sign-ins are over by it, on every site and
    /// in every frame: [`Auth::end_sign_in`] reads it.
    fn ending<T>(&self, now: i64, end: impl FnOnce() -> T) -> T {
        let mut ended = lock(&self.ended);
        let before = self.keys();
        let done = end();
        let left = self.keys();
        ended.note(before.difference(&left).cloned(), now);
        done
    }

    /// The key of each sign-in that has a session or a frame.
    fn keys(&self) -> BTreeSet<String> {
        let of = |p: &Person| p.key().to_owned();
        let mut keys: BTreeSet<_> = lock(&self.sessions)
            .values()
            .map(|k| of(&k.person))
            .collect();
        keys.extend(lock(&self.frames).values().map(|f| of(&f.person)));
        keys
    }

    /// A session for `person`: what the caller opens once the code
    /// [`Auth::finish`] gave was traded for them, or a test with a token
    /// had some other way. Returns the session id the cookie carries.
    pub fn open_session(&self, person: Person, now: i64) -> Result<String, String> {
        let id = self.ids.next_id().map_err(|e| e.to_string())?;
        let mut sessions = lock(&self.sessions);
        sessions.retain(|_, k| now - k.last <= IDLE);
        sessions.insert(
            id.clone(),
            Kept {
                person: person.opened(),
                last: now,
                family: id.clone(),
                site: None,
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
        let nonce = cookie_header.and_then(|h| cookie_of(h, cookie_names(site).1));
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
    /// family: the landing one and those handed from it to the chat, with
    /// the hand-offs under way. Every frame session of its person ends too: a frame's session is not tied
    /// to one browser's cookie, so it goes with the person.
    pub fn sign_out(&self, cookie_header: Option<&str>, now: i64) {
        self.sign_out_at(&self.sites.site(false), cookie_header, now);
    }

    /// [`Auth::sign_out`] on `site`, by its session cookie's name.
    pub fn sign_out_at(&self, site: &str, cookie_header: Option<&str>, now: i64) {
        self.sign_out_named(cookie_names(site).0, cookie_header, now);
    }

    fn sign_out_named(&self, name: &str, cookie_header: Option<&str>, now: i64) {
        self.ending(now, || {
            if let Some(was) = self.end_family(name, cookie_header, None) {
                self.end_frames(|p| p.is(&was));
            }
        });
    }

    /// Ends the family of the session the cookie `name` holds, its sessions
    /// and its hand-offs under way, unless it is `but`. Returns its person.
    fn end_family(
        &self,
        name: &str,
        cookie_header: Option<&str>,
        but: Option<&str>,
    ) -> Option<Person> {
        let id = session_named(cookie_header?, name)?;
        let mut sessions = lock(&self.sessions);
        let (family, person) = sessions
            .get(id)
            .filter(|k| Some(k.family.as_str()) != but)
            .map(|k| (k.family.clone(), k.person.clone()))?;
        sessions.retain(|_, k| k.family != family);
        drop(sessions);
        // Memory only: `take` opens no session for a family that has none
        // left, whether its hand-offs went here or not.
        lock(&self.handoffs).retain(|_, h| h.family != family);
        Some(person)
    }

    /// Ends the sign-in of `person`, whose token was not taken, on each site
    /// with its hand-offs under way and its frames. A token that has run out,
    /// or does within [`OWN_END`], ends its own sign-in alone: the others end
    /// by what the code host says of their own tokens. One that the code host
    /// refuses before that ends each sign-in of the account, by its number; by
    /// the login where the number is not known. One that opened after the
    /// question began, when `person` was [`Person::looked_up`], has a newer
    /// token and stays, with all that is its own. It is the same where the
    /// sign-in ended since the question began. Where it was over before, or was
    /// lent no token for the question, nothing was refused, and no other ends
    /// for it. Each answer is told here once: a second time would count as
    /// another question's.
    pub fn end_sign_in(&self, person: &Person, now: i64) {
        let ran_out = person.runs_out(now);
        let over = self.holder(person.key()).is_none();
        if !ran_out && over && !lock(&self.ended).refused_since(person, now) {
            return;
        }
        let its = |p: &Person| match ran_out {
            true => p.key() == person.key(),
            false => p.is(person) && p.was_there_for(person),
        };
        self.ending(now, || {
            lock(&self.sessions).retain(|_, k| !its(&k.person));
            lock(&self.handoffs).retain(|_, h| !its(&h.person));
            self.end_frames(its);
        });
    }

    /// Ends the frame sessions of whom `its` names, and the frame codes made
    /// for them.
    fn end_frames(&self, its: impl Fn(&Person) -> bool) {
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
        let code = self.ids.next_id().map_err(|e| e.to_string())?;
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
    /// made for, while the person's sign-in lives. Another seat's try leaves
    /// the code as it is. The answer is a new frame session of the same
    /// person.
    pub fn frame_take(
        &self,
        seat: Seat<'_>,
        code: &str,
        verifier: &str,
        now: i64,
    ) -> Option<String> {
        let id = self.ids.next_id().ok()?;
        // Held to the end: `end_frames` takes the codes before the frames,
        // so it finds the code or the session made of it.
        let mut codes = lock(&self.frame_codes);
        codes.get(code).filter(|c| c.seat == seat.name())?;
        let c = codes.remove(code)?;
        if now - c.at > HANDOFF_TTL
            || !answers(verifier, &c.challenge)
            || !lock(&self.sessions)
                .values()
                .any(|k| k.person.key() == c.person.key())
        {
            return None;
        }
        let mut frames = lock(&self.frames);
        frames.retain(|_, f| now - f.last <= IDLE);
        let its = |f: &Frame| f.person.is(&c.person);
        if frames.values().filter(|f| its(f)).count() >= FRAMES_EACH {
            let oldest = frames
                .iter()
                .filter(|(_, f)| its(f))
                .min_by_key(|(_, f)| f.last)
                .map(|(k, _)| k.clone());
            oldest.and_then(|k| frames.remove(&k));
        }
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
    /// live session's clock starts again. The kept end of its token ends the
    /// sign-in it came from, and no other.
    pub fn frame_person(&self, seat: Seat<'_>, id: &str, now: i64) -> Option<Person> {
        let mut frames = lock(&self.frames);
        let f = frames.get_mut(id).filter(|f| f.seat == seat.name())?;
        if now - f.last > IDLE {
            frames.remove(id);
            return None;
        }
        if f.person.ended(now) {
            let person = f.person.clone();
            drop(frames);
            self.end_sign_in(&person, now);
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
            .is_some_and(|f| f.seat == seat.name() && now - f.last <= IDLE && !f.person.ended(now))
    }

    /// Ends one frame session of `seat`, as its program signs the person
    /// out. Whether it was there.
    pub fn frame_end(&self, seat: Seat<'_>, id: &str, now: i64) -> bool {
        self.ending(now, || {
            let mut frames = lock(&self.frames);
            let its = frames.get(id).is_some_and(|f| f.seat == seat.name());
            its && frames.remove(id).is_some()
        })
    }

    /// A landing session for `person` without GitHub's web flow: for a test.
    pub fn session_for(&self, person: Person, now: i64) -> Result<String, String> {
        self.open_session(person, now)
    }

    /// How many sign-ins are kept under way: for a test.
    pub fn pending(&self) -> usize {
        lock(&self.states).len()
    }
}

/// The sign-in a full table drops: the oldest of the address that holds the
/// most, or the oldest of all where that is few or those without an address
/// are as many.
/// Between two addresses that hold as many it is the older sign-in.
fn one_to_drop(states: &HashMap<String, Pending>) -> Option<String> {
    let mut held: HashMap<Option<Caller>, (usize, Reverse<i64>)> = HashMap::new();
    for p in states.values() {
        let (many, oldest) = held.entry(p.from).or_insert((0, Reverse(p.at)));
        *many += 1;
        *oldest = Reverse(oldest.0.min(p.at));
    }
    let unnamed = held.remove(&None).map_or(0, |(many, _)| many);
    let most = held
        .into_iter()
        .max_by_key(|(_, held)| *held)
        .filter(|(_, (many, _))| *many > unnamed.max(STATES_FEW))
        .map(|(from, _)| from);
    states
        .iter()
        .filter(|(_, p)| most.is_none_or(|from| p.from == from))
        .min_by_key(|(_, p)| p.at)
        .map(|(state, _)| state.clone())
}

/// A cookie's value in a `Cookie` header. Only a space or a tab may stand
/// before its name: another blank is part of the name.
fn cookie_of<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header
        .split(';')
        .filter_map(|p| p.trim_matches([' ', '\t']).split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn is_id(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The session id in the cookie `name` of a `Cookie` header, if it holds one
/// that could be ours.
fn session_named<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    cookie_of(header, name).filter(|v| is_id(v))
}

/// The names of the session's and the nonce's cookies on `site`: with the
/// `__Host-` prefix on https, where a browser keeps it to that origin. Over
/// http a browser refuses the prefix, and the settings allow a host site on
/// http only under a suffix of one label, where no other name can set a cookie
/// this one is sent (`settings::host_sites_apart`).
pub fn cookie_names(site: &str) -> (&'static str, &'static str) {
    if site.starts_with("https://") {
        (HOST_COOKIE, HOST_NONCE)
    } else {
        (COOKIE, NONCE)
    }
}

/// The `Set-Cookie` value of a new session on `site`: host-only, so it goes
/// to that site alone; `Secure` when the site is https.
pub fn set_cookie(site: &str, id: &str) -> String {
    cookie(site, &format!("{}={id}", cookie_names(site).0), "/", IDLE)
}

/// The `Set-Cookie` value that forgets the session in the browser.
pub fn clear_cookie(site: &str) -> String {
    cookie(site, &format!("{}=", cookie_names(site).0), "/", 0)
}

/// The `Set-Cookie` value of a sign-in's nonce.
pub fn nonce_cookie(site: &str, nonce: &str) -> String {
    let pair = format!("{}={nonce}", cookie_names(site).1);
    cookie(site, &pair, nonce_path(site), STATE_TTL)
}

/// The `Set-Cookie` value that forgets the nonce once it is used.
pub fn clear_nonce(site: &str) -> String {
    let pair = format!("{}=", cookie_names(site).1);
    cookie(site, &pair, nonce_path(site), 0)
}

/// Where a browser sends the nonce back: on https everywhere, as the
/// `__Host-` prefix asks, and from a host site; else to the sign-in's paths
/// only.
fn nonce_path(site: &str) -> &'static str {
    let first = site.split(['.', ':']).nth(1).unwrap_or("");
    if site.starts_with("https://") || first.ends_with(settings::HOST_LABEL) {
        "/"
    } else {
        "/auth"
    }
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
