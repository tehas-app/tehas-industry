//! The lender the adapter hosts ask for a person's token (I-P15b, #2926).
//!
//! A press opens its handle as the person; the host asks this lender for
//! their token at every call, and a key of no session answers signed-out
//! with nothing sent. The token lives in the memory of this process alone,
//! in the session that holds it: it rides once, on the press call to the
//! adapter host, and in no log, page, URL, error or session record. The
//! agent's shell and the factory's adapters inherit neither it nor the
//! workshop's open sockets: the lender is reached only in-process, and
//! what it lends is the session's own token, for the pass alone.

use std::sync::Arc;

use tehas_adapter_api::site::Lender;
use tehas_ports::{AccountId, At, PersonKey, PersonToken, Secret, Token};

use workshop_auth::Auth;

/// The workshop's lender: it knows persons only as the sessions of `auth`
/// do, by their session's own key.
pub(crate) struct Sessions {
    auth: Arc<Auth>,
}

impl Sessions {
    pub(crate) fn new(auth: Arc<Auth>) -> Arc<Sessions> {
        Arc::new(Sessions { auth })
    }
}

impl Lender for Sessions {
    fn lend(&self) -> Option<Token> {
        // The App's own token is the seam's business, not this lender's.
        None
    }

    /// The person of the session `key` names, with the account id and the
    /// true end the gateway answered. Nothing is lent after the kept end.
    fn person(&self, key: &PersonKey) -> Option<PersonToken> {
        let person = self.auth.person_by_key(key.as_str(), net::now())?;
        Some(PersonToken::new(
            Token::new(
                Secret::new(person.token().to_owned()),
                At::new(person.ends()),
            ),
            AccountId::new(person.account().to_owned()),
        ))
    }
}
