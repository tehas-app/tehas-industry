//! What is known of a signed-in person, the places to trade a sign-in's code
//! in, the names of the workshop's sites, and a frame's verifier.
//!
//! The Interface's program (tehas-app/tehas-interface) signs people in and
//! holds their sessions. The workshop keeps each one's token in memory only,
//! under a handle that it gives the program (AGENTS.md rule 5). A restart
//! signs everyone out.
//!
//! GitHub's side of a sign-in, its link and the code's exchange, is the
//! workshop's, through tehas's identity port, so this crate holds no GitHub
//! client and no forge settings.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicU64, AtomicUsize};

use base64::Engine;
use redact::Secret;
use settings::secrets::{random_id, same};
use sha2::{Digest, Sha256};

/// The most sign-ins whose codes are traded at once. Each is a connection to
/// the adapter host of the home row, which takes 16 callers at once: this is
/// half of them, so the other half is left to the rest of the workshop.
pub const TRADES_MAX: usize = 8;
/// A refusal this many seconds before a token's known end is that end. It is
/// known from the seconds the code host gave the token, by this host's clock,
/// so the two differ by the answer's way and by what a clock drifts.
const OWN_END: i64 = 5 * 60;

/// A signed-in person: their GitHub login and account id, the kept end of
/// their user token, and the Secret of it, which the pages write to GitHub
/// with. The token lives in this process's memory alone: nothing of it goes
/// to a keyring, a folder or a file, and a restart leaves nothing to sweep.
/// The key is the sign-in's own: a random word made with the person, for it
/// rides in the adapter's frames while the handle must not. Two browsers of
/// one person are two sign-ins with two keys and two tokens. The `Debug` of
/// a person shows the token as `Secret(..)` and nothing of it elsewhere.
#[derive(Clone, Debug)]
pub struct Person {
    pub login: String,
    /// GitHub's account id, as the exchange answered it. One that
    /// [`Person::new`] makes is "1".
    account: String,
    token: Secret,
    /// The token's true end, in seconds since the epoch, as the gateway
    /// answered it.
    ends: i64,
    /// The sign-in's key: what the workshop's lender knows this person by.
    key: String,
    /// Which sign-in of this run it is, counted from the first; 0 before it is
    /// opened. Its frames have the same.
    nth: u64,
    /// The last sign-in there was when this was looked up; every one there is,
    /// where it was not.
    seen: u64,
}

/// How many sign-ins were opened in this run, with each time that some were
/// ended. Sign-ins are in memory only, so both begin anew with the process.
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
    /// A person with a token, for a test: of account "1", with a kept end far
    /// away.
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
            // A key without randomness would let one sign-in lend another's
            // token, so the word comes from the system's source and the
            // process stops when that one cannot answer.
            key: random_id().expect("the system hands out random words"),
            nth: 0,
            seen: u64::MAX,
        }
    }

    /// The same person, whose sign-in opens now.
    #[must_use]
    pub fn opened(self) -> Person {
        let nth = SIGN_INS.fetch_add(1, SeqCst) + 1;
        Person { nth, ..self }
    }

    /// The same person, looked up now: who asks the code host with their token
    /// does this right before, so that whoever ends the sign-ins of a refused
    /// token knows when the question began. The order is a count, never the clock.
    #[must_use]
    pub fn looked_up(&self) -> Person {
        Person {
            seen: SIGN_INS.load(SeqCst),
            ..self.clone()
        }
    }

    /// Whether the refusal of `asked`'s token may end this sign-in of the same
    /// person: not another one that opened after the question began.
    pub fn was_there_for(&self, asked: &Person) -> bool {
        self.key == asked.key || self.nth <= asked.seen
    }

    /// How many sign-ins there were when this was looked up.
    pub(crate) fn seen(&self) -> u64 {
        self.seen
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

    /// The sign-in's key: what the lender knows this person by.
    pub fn key(&self) -> &str {
        &self.key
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
    /// and the sign-in goes with it.
    pub fn ended(&self, now: i64) -> bool {
        now >= self.ends
    }
}

/// The workshop's sites as a browser reaches them, from the settings.
#[derive(Debug, Clone, Default)]
pub struct Sites {
    /// The landing site's origin as a browser reaches it (`[workshop] url`).
    /// The chat's site is the same with `chat` for `industry`.
    origin: String,
    /// The factories of `[workshop]`, each of which has a site of its own.
    factories: BTreeSet<String>,
    /// Whether each factory's ticket pages are on its host site.
    host_sites: bool,
}

impl Sites {
    /// The landing site at `origin` and the chat's, and no factory's.
    pub fn new(origin: String) -> Sites {
        Sites {
            origin,
            ..Sites::default()
        }
    }

    /// The same, with a site of its own for each of `factories`, the factories
    /// of `[workshop]`.
    #[must_use]
    pub fn with_factories(mut self, factories: impl IntoIterator<Item = String>) -> Sites {
        self.factories = factories.into_iter().collect();
        self
    }

    /// The same, with each factory's ticket pages on its host site,
    /// `<factory>-host.<suffix>` ([`settings::HOST_LABEL`]), when `on`.
    #[must_use]
    pub fn with_host_sites(mut self, on: bool) -> Sites {
        self.host_sites = on;
        self
    }

    /// The origin of the landing site, or of the chat's.
    pub fn site(&self, chat: bool) -> String {
        let landing = self.origin.trim_end_matches('/').to_owned();
        if chat {
            settings::dashboard_origin(&landing, settings::CHAT_NAME).unwrap_or(landing)
        } else {
            landing
        }
    }

    /// The origin of `factory`'s site, `<factory>.<suffix>` as the landing
    /// site's origin names the suffix, when it is a factory of `[workshop]`
    /// and the landing site's origin has the shape that names one.
    pub fn factory_site(&self, factory: &str) -> Option<String> {
        if !self.factories.contains(factory) {
            return None;
        }
        settings::dashboard_origin(&self.site(false), factory)
    }

    /// The origin of `factory`'s host site, when there are host sites and it
    /// is a factory of `[workshop]`.
    pub fn host_site(&self, factory: &str) -> Option<String> {
        if !self.host_sites || !self.factories.contains(factory) {
            return None;
        }
        settings::host_origin(&self.site(false), factory)
    }

    /// The factory whose host site's first label is `first`, if any.
    pub fn host_factory(&self, first: &str) -> Option<&str> {
        let f = first
            .strip_suffix(settings::HOST_LABEL)
            .filter(|_| self.host_sites)?;
        self.factories.get(f).map(String::as_str)
    }
}

/// The [`TRADES_MAX`] places to trade a sign-in's code in.
#[derive(Debug, Default)]
pub struct Trades(Arc<AtomicUsize>);

/// One of the places of [`Trades`], given back when it is dropped, however the
/// trade ends.
#[derive(Debug)]
pub struct Trade(Arc<AtomicUsize>);

impl Trades {
    /// A place to trade a code in, or None when each is taken.
    pub fn place(&self) -> Option<Trade> {
        let one_more = |taken| (taken < TRADES_MAX).then_some(taken + 1);
        let taken = self.0.try_update(SeqCst, SeqCst, one_more);
        taken.ok().map(|_| Trade(Arc::clone(&self.0)))
    }
}

impl Drop for Trade {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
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
