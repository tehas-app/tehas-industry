//! How a handle's reads go out as its actor: the credential and the holder
//! a request spends, the request itself, and GitHub's answer judged once.
//! The identity and code host reads of slice 4 all ask through here.
//!
//! The factory's account, minted here or handed in, spends one holder per
//! owner: an App is installed once on an owner, and the installation is
//! what GitHub budgets. A person spends their own; an anonymous caller the
//! anonymous one. A deploy credential reads git alone, never GitHub's API.

use serde::Serialize;
use serde::de::DeserializeOwned;
use tehas_ports::{Covers, Holder, HolderId, Outcome, Refusal, Secret, Unread};

use super::super::outcome;
use super::super::pools::{Asked, GRAPHQL};
use super::super::site::{Cred, Handle};
use super::super::wire::Ask;
use crate::{Answer, Method};

/// GitHub's answer to a GraphQL question that came back whole.
#[derive(serde::Deserialize)]
struct Data<T> {
    data: T,
}

/// A GraphQL request's body: the question and its variables.
#[derive(Serialize)]
struct Question<'a, V> {
    query: &'a str,
    variables: V,
}

/// The body of the GraphQL request that asks `query` with `variables`, as
/// it is sent and as a replay matches it.
pub(crate) fn graphql_body(query: &str, variables: &impl Serialize) -> String {
    serde_json::to_string(&Question { query, variables }).unwrap_or_else(|_| String::from("{}"))
}

impl Handle {
    /// The bearer this handle's actor sends, if any, and the holder whose
    /// budget its requests spend.
    fn bearer(&mut self) -> Result<(Option<Secret>, Holder), Outcome> {
        let ours = Holder::Ours(HolderId::new(format!("owner:{}", self.shared.owner)));
        match self.cred.clone() {
            Cred::Ours(own) => Ok((Some(self.of_actor(own)?.secret), ours)),
            Cred::Given(_, _, own) => Ok((Some(self.of_actor(own)?.secret), ours)),
            Cred::Person(key, secret) => Ok((Some(secret), self.person_holder(&key))),
            Cred::Operator(secret) => Ok((Some(secret), operator_holder())),
            Cred::Anonymous => Ok((None, Holder::Anonymous(HolderId::new("anonymous")))),
            Cred::Deploy(_) => Err(Outcome::Refused(Refusal::Unsupported)),
        }
    }

    /// Sends `ask` as this handle's actor and gives GitHub's answer back
    /// unread, for a caller that reads a status of its own first.
    pub(crate) fn send_as_actor(&mut self, asked: Asked, mut ask: Ask) -> Result<Answer, Outcome> {
        let (token, holder) = self.bearer()?;
        ask.token = token;
        self.exchange(asked, ask, &holder)
    }

    /// GitHub's answer as an outcome. A credential GitHub no longer takes
    /// is told once: a person's or a given token's to the keyring, a kept
    /// token of the factory's dropped from the store.
    pub(crate) fn judged(&mut self, answer: &Answer, asked: Asked) -> Result<(), Outcome> {
        let judged = outcome::of(answer, asked, net::now());
        if judged == Err(Outcome::SignedOut) {
            match self.cred.clone() {
                Cred::Person(key, _) | Cred::Given(key, _, _) => self.shared.signed_out(&key),
                Cred::Ours(own) => {
                    let covers = Covers::Site(self.shared.site.clone());
                    // A token not dropped is refused again next time.
                    let _dropped = self.shared.tokens.forget(&covers, Some(own));
                }
                // `gh` keeps the operator's token: they sign in again there.
                Cred::Operator(_) | Cred::Deploy(_) | Cred::Anonymous => {}
            }
        }
        judged
    }

    /// A REST read of `path`, under the API root, as this handle's actor:
    /// GitHub's answer when it is done, else its outcome.
    pub(crate) fn rest_get(&mut self, path: String) -> Result<Answer, Outcome> {
        let answer = self.send_as_actor(Asked::Read, Ask::new(Method::GET, path))?;
        self.judged(&answer, Asked::Read)?;
        Ok(answer)
    }

    /// A REST read of `path` read as `T`; an answer that is not one is
    /// `Unread(Malformed)`.
    pub(crate) fn rest_read<T: DeserializeOwned>(&mut self, path: String) -> Result<T, Outcome> {
        let answer = self.rest_get(path)?;
        read(&answer.body)
    }

    /// `Refused(Unsupported)` for an anonymous handle, before anything is
    /// sent: GitHub's GraphQL answers no anonymous question. Every GraphQL
    /// read asks this first, also one that reads its answer itself.
    pub(crate) fn graphql_allowed(&self) -> Result<(), Outcome> {
        if matches!(self.cred, Cred::Anonymous) {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        Ok(())
    }

    /// A GraphQL question, its `data` read as `T`. An answer with an error
    /// in it is never read, whatever data it holds: its first error's type
    /// names the outcome (`outcome::of`).
    pub(crate) fn graphql_read<T: DeserializeOwned>(
        &mut self,
        query: &str,
        variables: &impl Serialize,
    ) -> Result<T, Outcome> {
        self.graphql_allowed()?;
        let mut ask = Ask::new(Method::POST, GRAPHQL);
        ask.body = Some(graphql_body(query, variables));
        let answer = self.send_as_actor(Asked::Query, ask)?;
        self.judged(&answer, Asked::Query)?;
        read::<Data<T>>(&answer.body).map(|d| d.data)
    }
}

/// The holder the operator's requests spend: the one person on this
/// machine whose tools are signed in, whatever their login.
pub(crate) fn operator_holder() -> Holder {
    Holder::Person(tehas_ports::AccountId::new("operator"))
}

/// `body` read as `T`, or `Unread(Malformed)`.
pub(crate) fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, Outcome> {
    serde_json::from_slice(body).map_err(|_| Outcome::Unread(Unread::Malformed))
}
