//! `Keyring`: the credentials a caller holds for the adapter, in memory.
//! A person's is the user token of their workshop session, kept under the
//! session's key with their login; a given token is the factory's, narrowed
//! and minted elsewhere (the wizard's), kept with its scope; a deploy
//! credential is a project's key or token.
//!
//! When GitHub no longer takes a credential, `signed_out` drops it and
//! tells the caller once per key, through the hook it was made with: the
//! workshop ends that login's sessions there (`Auth::end_login`). This
//! crate does not depend on workshop-auth, so the hook is how its sessions
//! hear.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use tehas_ports::{DeployCredential, PersonKey, Scope, Secret, Token};

/// What the keyring tells its caller: the key signed out, and the login of
/// a person's session, None for a given or deploy credential.
type SignedOut = Box<dyn Fn(&PersonKey, Option<&str>) + Send + Sync>;

/// The caller's credentials, by key.
pub(crate) struct Keyring {
    inner: Mutex<Ring>,
    signed_out: SignedOut,
}

#[derive(Default)]
struct Ring {
    persons: HashMap<PersonKey, (String, Secret)>,
    given: HashMap<PersonKey, (Token, Scope)>,
    deploy: HashMap<PersonKey, DeployCredential>,
    told: HashSet<PersonKey>,
    /// The person's token GitHub refused last, by key: handed in again, it
    /// is no new sign-in.
    refused: HashMap<PersonKey, Secret>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Keyring {
    /// An empty keyring that tells `signed_out` of each key GitHub no
    /// longer takes, once.
    pub(crate) fn new(
        signed_out: impl Fn(&PersonKey, Option<&str>) + Send + Sync + 'static,
    ) -> Self {
        Keyring {
            inner: Mutex::new(Ring::default()),
            signed_out: Box::new(signed_out),
        }
    }

    /// A person's session: their login and user token, under the session's
    /// key. A key signed in again is told of its next sign-out again.
    pub(crate) fn person(&self, key: PersonKey, login: &str, token: Secret) {
        let mut ring = lock(&self.inner);
        ring.told.remove(&key);
        ring.refused.remove(&key);
        ring.persons.insert(key, (login.to_owned(), token));
    }

    /// Whether `token` is the one GitHub refused last under `key`.
    pub(crate) fn refused_last(&self, key: &PersonKey, token: &str) -> bool {
        lock(&self.inner)
            .refused
            .get(key)
            .is_some_and(|s| s.expose() == token)
    }

    /// A token handed in for `Actor::Given`, and the scope it was minted
    /// with: it answers for that scope alone.
    pub(crate) fn give(&self, key: PersonKey, token: Token, scope: Scope) {
        let mut ring = lock(&self.inner);
        ring.told.remove(&key);
        ring.given.insert(key, (token, scope));
    }

    /// A project's deploy key or token.
    pub(crate) fn deploy_credential(&self, key: PersonKey, credential: DeployCredential) {
        lock(&self.inner).deploy.insert(key, credential);
    }

    /// The scope a given token was handed in with.
    pub(crate) fn given_scope(&self, key: &PersonKey) -> Option<Scope> {
        lock(&self.inner).given.get(key).map(|(_, s)| *s)
    }

    /// GitHub refused `secret`, held under `key`: drops it and tells the
    /// caller, as `signed_out`, unless the key holds another credential by
    /// now (a sign-in since the handle was made), which stays.
    pub(crate) fn refused(&self, key: &PersonKey, secret: &str) {
        let held = {
            let ring = lock(&self.inner);
            ring.persons
                .get(key)
                .map(|(_, s)| s.expose() == secret)
                .or_else(|| {
                    ring.given
                        .get(key)
                        .map(|(t, _)| t.secret.expose() == secret)
                })
        };
        if held != Some(false) {
            tehas_ports::Keyring::signed_out(self, key);
        }
    }

    /// The login of a person's session.
    pub(crate) fn login(&self, key: &PersonKey) -> Option<String> {
        lock(&self.inner).persons.get(key).map(|(l, _)| l.clone())
    }
}

impl tehas_ports::Keyring for Keyring {
    fn secret(&self, key: &PersonKey) -> Option<Secret> {
        lock(&self.inner).persons.get(key).map(|(_, s)| s.clone())
    }

    fn deploy(&self, key: &PersonKey) -> Option<DeployCredential> {
        lock(&self.inner).deploy.get(key).cloned()
    }

    fn given(&self, key: &PersonKey) -> Option<Token> {
        lock(&self.inner).given.get(key).map(|(t, _)| t.clone())
    }

    /// Drops the key's credential and tells the caller, once per key until
    /// it is handed a credential again.
    fn signed_out(&self, key: &PersonKey) {
        let login = {
            let mut ring = lock(&self.inner);
            if !ring.told.insert(key.clone()) {
                return;
            }
            ring.given.remove(key);
            let person = ring.persons.remove(key);
            person.map(|(login, secret)| {
                ring.refused.insert(key.clone(), secret);
                login
            })
        };
        (self.signed_out)(key, login.as_deref());
    }
}
