//! Identity, of every realm: who a handle acts as, an account by id or by
//! login, its standing, and whether it can be assigned. One trait,
//! `Identity`, and no writes. Tokens and a person's sign-in left the port
//! with the credential port, which answers them from its own rows.

use serde::{Deserialize, Serialize};

use crate::ids::opaque;
use crate::{Account, AccountId, Got, Login, Outcome, Refusal, Reports};

/// What an account may do on a project, least first, so a caller compares
/// levels: `none` < `read` < `triage` < `write` < `maintain` < `admin`. A
/// site without the triage or the maintain level folds triage into `read`
/// and maintain into `write`, so a level never reads higher than the site
/// grants. On the wire each is its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Standing {
    /// Nothing.
    None,
    /// Read only.
    Read,
    /// Read, and sort tickets and changes: marks, assignees, closing. No
    /// write to the code.
    Triage,
    /// Write.
    Write,
    /// Write, and manage the project short of its settings that matter
    /// most.
    Maintain,
    /// Everything, settings included.
    Admin,
}

opaque!(
    /// What a sign-in link carries, for the caller to match when the person
    /// comes back.
    SignInState
);
opaque!(
    /// What a finished sign-in hands back, for the credential port's
    /// exchange.
    SignInCode
);

/// Identity, for the realm of the site that made the handle.
pub trait Identity: Reports {
    /// Who this handle acts as.
    fn me(&mut self) -> Got<Account>;
    /// What an account of this realm may do on this project. The rule that
    /// reads it is the caller's; the port never says whether an act counts.
    fn standing(&mut self, who: &AccountId) -> Got<Standing>;
    /// The account a login names now, with its stable id: how a setting
    /// that gives logins becomes the ids authorisation reads. `not-found`
    /// when no account has that login.
    fn account_by_login(&mut self, login: &Login) -> Got<Account>;
    /// Whether an account can be assigned tickets on this project.
    fn assignable(&mut self, who: &AccountId) -> Got<bool>;
    /// Whether anyone may read the project: the code host's own fact
    /// (`Facts::public`), asked of identity so a caller that holds identity
    /// alone, such as the plugin gate, reads it. An identity that does not
    /// see the code host answers `Refused(Unsupported)`.
    fn public(&mut self) -> Got<bool> {
        Err(Outcome::Refused(Refusal::Unsupported))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_standing_is_ordered_least_first() {
        let all = [
            Standing::None,
            Standing::Read,
            Standing::Triage,
            Standing::Write,
            Standing::Maintain,
            Standing::Admin,
        ];
        assert!(all.windows(2).all(|w| w[0] < w[1]));
        assert!(Standing::Triage < Standing::Write);
        assert!(Standing::Maintain >= Standing::Write);
    }
}
