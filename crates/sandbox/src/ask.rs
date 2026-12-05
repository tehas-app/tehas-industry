//! The one question the decision needs, put to the identity port: what a
//! login's account may do on the product repository. Every failure is
//! [`Answer::Unread`], never a guess, and nothing is kept: each connection
//! asks again.

use tehas_ports::{Identity, Login, Outcome, Realm};

use crate::Answer;

/// What GitHub says now of `login` on the product repository `who` is a
/// handle of. The caller makes `who` as the factory's acting App, its
/// installation on the factory's product repository, narrowed to reads;
/// a person's own token never answers for their access. Text that is no GitHub login is not sent:
/// [`Answer::Unread`], with no request.
pub fn ask(who: &mut dyn Identity, login: &str) -> Answer {
    if !queue::login::is_login(login) {
        return Answer::Unread;
    }
    let account = match who.account_by_login(&Login::new(login.to_ascii_lowercase())) {
        Ok(account) => account,
        Err(Outcome::NotFound) => return Answer::NoAccount,
        Err(_) => return Answer::Unread,
    };
    // An account of another realm, or with no id to ask a standing by, is
    // no answer about this login on GitHub.
    let (Realm::CodeHost, Some(id)) = (account.realm, account.id.as_ref()) else {
        return Answer::Unread;
    };
    match who.standing(id) {
        Ok(standing) => Answer::Read {
            login: account.login.as_str().to_owned(),
            kind: account.kind,
            standing,
        },
        // Renamed or deleted since it was found: GitHub has no account of
        // the login now.
        Err(Outcome::NotFound) => Answer::NoAccount,
        Err(_) => Answer::Unread,
    }
}
