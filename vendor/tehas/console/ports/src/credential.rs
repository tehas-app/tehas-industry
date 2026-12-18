//! The credential port: the App's facts, a token of the App narrowed to
//! one project and one scope, the exchange of a finished sign-in for a
//! person's token, and the making of a new App. One trait,
//! `Credentials`, and the holder of the long-lived credentials beside
//! it. Every call is one project's call: the adapter makes one
//! connection and one instance per call and keeps nothing between two.

use serde::{Deserialize, Serialize};

use crate::ids::opaque;
use crate::{
    Account, Got, Login, ProjectId, ProjectName, Reports, Scope, Secret, SignInCode, Token, WebLink,
};

opaque!(
    /// What the page that makes a new App hands back, once, for
    /// `Credentials::app_made`.
    SetupCode
);

/// The App itself: its account, what it holds on it, the accounts it is
/// installed on, and whether it is installed on this instance's project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AppFacts {
    /// The App's own account.
    pub account: Account,
    /// Each permission the App holds and its level, in the site's words.
    pub grants: Vec<(String, String)>,
    /// The accounts the App is installed on.
    pub on: Vec<Login>,
    /// Whether the App is installed on this instance's project.
    pub here: bool,
}

new!(
    AppFacts {
        account: Account,
        grants: Vec<(String, String)>,
        on: Vec<Login>
    },
    here
);

/// A token of the App, with the project it was minted for and the scope
/// it was minted under.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Minted {
    /// The token.
    pub token: Token,
    /// The scope it was minted for, alone.
    pub scope: Scope,
    /// The project it is good for, alone.
    pub project: ProjectName,
    /// The project's own id, the one the code host's facts give.
    pub id: ProjectId,
}

new!(Minted {
    token: Token,
    scope: Scope,
    project: ProjectName,
    id: ProjectId
});

/// A person and their token, for the caller's keyring.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SignedIn {
    /// The person's account.
    pub account: Account,
    /// Their token, with its end.
    pub token: Token,
}

new!(SignedIn {
    account: Account,
    token: Token
});

/// The long-lived credentials of a new App, given once. No secret of it
/// prints and none is ever serialized.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AppMade {
    /// The App, as the site names it.
    pub app: String,
    /// Its account's login.
    pub login: Login,
    /// The key that signs its assertions.
    pub key: Secret,
    /// Its client, where the site gave one.
    pub client: Option<Client>,
}

new!(
    AppMade {
        app: String,
        login: Login,
        key: Secret
    },
    client
);

/// The App's client: its id in the clear and its secret.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Client {
    /// The client's id.
    pub id: String,
    /// The client's secret.
    pub secret: Secret,
}

new!(Client {
    id: String,
    secret: Secret
});

/// One project's credential calls. Every call is one connection and one
/// instance; nothing is kept between two.
pub trait Credentials: Reports + Send {
    /// What the site says of the App. `NotFound`: the site does not
    /// know it, as just after it was made. `SignedOut`: it does not
    /// take the key it signs with, or this machine's clock is off.
    fn app(&mut self) -> Got<AppFacts>;
    /// Whether `name` names a group and not a person. `NotFound`: the
    /// site knows no such account. Asks no credential.
    fn is_group(&mut self, name: &Login) -> Got<bool>;
    /// A token of the App for this project alone and `scope` alone.
    /// `NotFound`: the App is not installed here. `Forbidden`: it may
    /// not do what the scope needs. Only a `Scope::Full` token may
    /// lack a permission the caller's need does not name; every other
    /// scope is whole or refused.
    fn mint(&mut self, scope: Scope) -> Got<Minted>;
    /// The person behind a finished sign-in, and their token, for the
    /// caller's keyring. `back` is where the person goes after the
    /// exchange. `Forbidden`: the code was never taken.
    /// `Unavailable` with `sent` of `Maybe`: the code may have been
    /// spent.
    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn>;
    /// The long-lived credentials of a new App, for the setup code that
    /// made it. The code works once: asked again, or for a code that
    /// was never taken, the call is `Forbidden`.
    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade>;
}

/// What holds the App's long-lived credentials: its signing key and its
/// client secret. A caller asks it only while a credential call this
/// caller opened is in flight. Named `Holder` by no one: the ledger's
/// `Holder` holds who pays, not what signs.
pub trait CredentialHolder: Send + Sync {
    /// The App's assertion, signed now, with its end. It takes nothing,
    /// so it signs nothing but itself. `None` where the holder has no
    /// key: the call that would sign goes unsent.
    fn assertion(&self) -> Option<Token>;
    /// The App's client, where it has one.
    fn client(&self) -> Option<Client>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_answer_of_the_credential_port_prints_a_secret() {
        let made = AppMade::new("app".to_string(), Login::new("app"), Secret::new("hunter2"));
        assert!(!format!("{made:?}").contains("hunter2"));
        let mut with_client =
            AppMade::new("app".to_string(), Login::new("app"), Secret::new("hunter2"));
        with_client.client = Some(Client::new("client".to_string(), Secret::new("hunter2")));
        assert!(!format!("{with_client:?}").contains("hunter2"));
        let minted = Minted::new(
            Token::new(Secret::new("hunter2"), crate::At::new(1)),
            Scope::Read,
            ProjectName::new("p/w"),
            ProjectId::new("1"),
        );
        assert!(!format!("{minted:?}").contains("hunter2"));
    }

    #[test]
    fn a_new_answer_leaves_its_rest_empty_false_or_none() {
        let facts = AppFacts::new(
            Account::new(
                crate::Realm::CodeHost,
                Login::new("app"),
                crate::AccountKind::Bot,
            ),
            Vec::new(),
            Vec::new(),
        );
        assert!(!facts.here);
        assert!(made_none().is_none());
    }

    fn made_none() -> Option<Client> {
        AppMade::new("a".to_string(), Login::new("a"), Secret::new("k")).client
    }
}
