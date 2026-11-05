//! Signing in with GitHub (spec `docs/specs/2026-11-05-ticket-state.md`,
//! "Sign-in"): nothing of foreman is served without it.
//!
//! foreman's App signs a person in with GitHub's web flow and keeps their
//! user token in memory only, under a random session id that their browser
//! holds as a cookie (AGENTS.md rule 5). A restart signs everyone out. The
//! rules about cookies, states and where a person may be sent back to are
//! pure, here, so they are tested without a browser.

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::sync::{Arc, Mutex};

use crate::github::Gh;

/// The cookie that holds a session id.
pub const COOKIE: &str = "industry_session";
/// How long a sign-in may take, from the button to GitHub's answer, in seconds.
pub const STATE_TTL: i64 = 600;
/// How long a session lives without a request, in seconds.
pub const IDLE: i64 = 12 * 3600;
/// The most sign-ins under way at once: a page that is reloaded in a loop
/// must not fill the memory.
const STATES_MAX: usize = 1024;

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
    /// GitHub sends people back to `<origin>/auth/callback`.
    pub origin: String,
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

/// Where a person goes once signed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Back {
    /// The chat's site, or else the landing site.
    pub chat: bool,
    pub path: String,
}

struct Kept {
    person: Person,
    last: i64,
}

/// The sign-ins under way and the sessions, in memory.
pub struct Auth {
    pub oauth: Oauth,
    gh: Arc<Gh>,
    states: Mutex<HashMap<String, (i64, Back)>>,
    sessions: Mutex<HashMap<String, Kept>>,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Auth")
            .field("oauth", &self.oauth)
            .finish_non_exhaustive()
    }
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

    /// Where GitHub's sign-in starts for someone who will come back to
    /// `back`. The state is random and kept until GitHub's answer uses it.
    pub fn start(&self, back: Back, now: i64) -> Result<String, String> {
        let state = random_id()?;
        let mut states = lock(&self.states);
        states.retain(|_, (at, _)| now - *at <= STATE_TTL);
        if states.len() >= STATES_MAX {
            return Err("too many sign-ins are under way; try again in a few minutes".into());
        }
        states.insert(state.clone(), (now, back));
        Ok(authorize_url(&self.oauth, &state))
    }

    /// GitHub's answer: the state must be one this server gave out, once,
    /// in the last [`STATE_TTL`] seconds. The code is exchanged for the
    /// person's token, and a session opened. Returns the session id and
    /// where they go next.
    pub async fn finish(
        &self,
        code: &str,
        state: &str,
        now: i64,
    ) -> Result<(String, Back), String> {
        let back = {
            let mut states = lock(&self.states);
            match states.remove(state) {
                Some((at, back)) if now - at <= STATE_TTL => back,
                _ => {
                    return Err(
                        "the sign-in is not one this server started, or it took too long".into(),
                    );
                }
            }
        };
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
        Ok((id, back))
    }

    /// Forgets the session the cookie names.
    pub fn sign_out(&self, cookie_header: Option<&str>) {
        if let Some(id) = cookie_header.and_then(session_of) {
            lock(&self.sessions).remove(id);
        }
    }

    /// A session opened for `person`, without GitHub: for a test.
    pub fn open_for_test(&self, person: Person, now: i64) -> String {
        let id = random_id().unwrap_or_else(|_| "test".into());
        lock(&self.sessions).insert(id.clone(), Kept { person, last: now });
        id
    }
}

/// GitHub's authorize URL for `state`.
pub fn authorize_url(oauth: &Oauth, state: &str) -> String {
    format!(
        "{}/login/oauth/authorize?client_id={}&redirect_uri={}&state={state}&allow_signup=false",
        oauth.web.trim_end_matches('/'),
        form(&oauth.client_id),
        form(&callback(&oauth.origin)),
    )
}

/// Where GitHub sends a person back to.
pub fn callback(origin: &str) -> String {
    format!("{}/auth/callback", origin.trim_end_matches('/'))
}

/// The session id in a `Cookie` header, if it holds one that could be ours.
pub fn session_of(header: &str) -> Option<&str> {
    header
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v)
        .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The `Set-Cookie` value of a new session. It is sent to the landing site
/// and the chat's site both, so `Domain` is the name they share; `Secure`
/// when the site is https.
pub fn set_cookie(origin: &str, id: &str) -> String {
    cookie(origin, &format!("{COOKIE}={id}"), IDLE)
}

/// The `Set-Cookie` value that forgets the session in the browser.
pub fn clear_cookie(origin: &str) -> String {
    cookie(origin, &format!("{COOKIE}="), 0)
}

fn cookie(origin: &str, pair: &str, max_age: i64) -> String {
    let mut c = format!("{pair}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}");
    if let Some(d) = shared_domain(origin) {
        c.push_str(&format!("; Domain={d}"));
    }
    if origin.starts_with("https://") {
        c.push_str("; Secure");
    }
    c
}

/// The name the landing site and the chat's site share: the landing host
/// without its first label, `industry`. None when the host is only that.
pub fn shared_domain(origin: &str) -> Option<String> {
    let host = origin.split_once("://")?.1;
    let host = host.split(':').next()?;
    let rest = host
        .strip_prefix(settings::INDUSTRY_NAME)?
        .strip_prefix('.')?;
    (!rest.is_empty()).then(|| rest.to_owned())
}

/// The `back` a sign-in link carries: a path on the site the person was on.
/// Anything else is the site's front page, so no link can send a person
/// signing in to another site.
pub fn back_of(chat: bool, path: Option<&str>) -> Back {
    let ok = |p: &&str| {
        p.starts_with('/')
            && !p.starts_with("//")
            && p.len() <= 512
            && p.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
    };
    Back {
        chat,
        path: path.filter(ok).unwrap_or("/").to_owned(),
    }
}

/// The URL a person goes to once signed in.
pub fn back_url(origin: &str, back: &Back) -> String {
    let site = if back.chat {
        settings::dashboard_origin(origin, settings::CHAT_NAME).unwrap_or_else(|| origin.to_owned())
    } else {
        origin.to_owned()
    };
    format!("{}{}", site.trim_end_matches('/'), back.path)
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
