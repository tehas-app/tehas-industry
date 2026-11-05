//! Signing in with GitHub (spec `docs/specs/2026-11-05-ticket-state.md`,
//! "Sign-in"): nothing of foreman is served without it.
//!
//! foreman's App signs a person in with GitHub's web flow and keeps their
//! user token in memory only, under a random session id that their browser
//! holds as a cookie (AGENTS.md rule 5). A restart signs everyone out.
//!
//! Each site, the landing site and the chat's, runs its own sign-in with its
//! own callback and holds its own host-only cookie. A cookie with a `Domain`
//! is refused by browsers on a one-label name such as `koala`, and where it
//! is taken it would reach every factory's dashboard under the same name.
//! Once a person has allowed the App, the second site's sign-in passes
//! through GitHub without a question.
//!
//! The rules about cookies, states and where a person may be sent back to
//! are pure, here, so they are tested without a browser.

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::sync::{Arc, Mutex};

use crate::github::Gh;

/// The cookie that holds a session id.
pub const COOKIE: &str = "industry_session";
/// The cookie that ties a sign-in to the browser that started it, so no one
/// can hand a person a callback that signs them in as someone else.
pub const NONCE: &str = "industry_signin";
/// How long a sign-in may take, from the button to GitHub's answer, in seconds.
pub const STATE_TTL: i64 = 600;
/// How long a session lives without a request, in seconds.
pub const IDLE: i64 = 12 * 3600;
/// The most sign-ins kept under way at once. A full table drops its oldest,
/// so a flood of starts delays no one but the oldest of them.
pub const STATES_MAX: usize = 1024;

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
    /// The landing site's origin as a browser reaches it (`[foreman] url`).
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
}

/// The sign-ins under way and the sessions, in memory.
pub struct Auth {
    pub oauth: Oauth,
    gh: Arc<Gh>,
    states: Mutex<HashMap<String, Pending>>,
    sessions: Mutex<HashMap<String, Kept>>,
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
        }
    }

    /// The person a request's `Cookie` header names, if their session is
    /// live; a live session's clock starts again.
    pub fn person(&self, cookie_header: Option<&str>, now: i64) -> Option<Person> {
        let id = session_of(cookie_header?)?;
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
        Ok(Started {
            url: authorize_url(&self.oauth, site, &state),
            nonce,
        })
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
        let id = random_id()?;
        let mut sessions = lock(&self.sessions);
        sessions.retain(|_, k| now - k.last <= IDLE);
        sessions.insert(
            id.clone(),
            Kept {
                person: Person::new(login, token),
                last: now,
            },
        );
        Ok((id, pending.path))
    }

    /// Forgets the session the cookie names.
    pub fn sign_out(&self, cookie_header: Option<&str>) {
        if let Some(id) = cookie_header.and_then(session_of) {
            lock(&self.sessions).remove(id);
        }
    }

    /// How many sign-ins are kept under way: for a test.
    pub fn pending(&self) -> usize {
        lock(&self.states).len()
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
    cookie_of(header, COOKIE).filter(|v| is_id(v))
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

/// 32 random bytes as hex, from the kernel.
fn random_id() -> Result<String, String> {
    let mut b = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| format!("/dev/urandom: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}
