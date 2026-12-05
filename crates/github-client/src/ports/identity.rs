//! The identity handle on GitHub, with the factory's tokens: kept in the
//! site's `TokenStore`, or minted with the App's key and kept there. A
//! given token is answered as it was handed in, never minted. A keyless
//! site mints nothing. Each mint spends the App's own budget, under
//! `Holder::Ours(app id)`, not an installation's.
//!
//! One token covers the project its handle is for (`Covers::Site`), or a
//! set of projects one installation covers (`Covers::Projects`, the
//! installation being the grant). A set with a project of another owner is
//! `Forbidden` before any request; one with a repository the installation
//! does not cover GitHub refuses with a 422 ("not installed on all
//! repositories"), which is `Forbidden` too, with nothing kept.
//!
//! GitHub spells an App's account two ways, `name[bot]` in REST and `name`
//! in GraphQL; `login` folds both to one `Login`, once, here, and
//! `account_of` makes every `Account` the adapter answers from it.
//! `account_of` alone decides which account is the factory's own: GitHub
//! types it `Bot` and its id is the user id of the App's bot account, the
//! login aside (tehas #3028). `me` reads that account, `<slug>[bot]`, from
//! GitHub as the handle's actor, and the site keeps its id when the
//! program gave none and the login was read fresh from `/app`.
//!
//! The reads of other accounts and of standing are in `accounts` (slice
//! 4), and how a handle's reads go out as its actor in `ask`. A person's
//! sign-in waits for the workshop's slice (20a): the site holds the OAuth
//! client's id and no secret to finish one with.

mod accounts;
mod ask;
pub(crate) mod device;

pub(crate) use accounts::id_of;
pub(crate) use ask::read;
#[cfg(test)]
pub(crate) use {accounts::standing_of, ask::graphql_body};

use serde::Deserialize;
use tehas_ports::{
    Account, AccountId, AccountKind, At, Covers, GrantId, Holder, HolderId, Identity, Kept, Login,
    Outcome, ProjectName, Realm, Refusal, Scope, Secret, SignInCode, SignInState, Standing, Token,
    TokenStore, WebLink,
};

use super::outcome;
use super::pools::Asked;
use super::site::{Cred, Handle, Shared};
use super::wire::Ask;
use crate::{Method, encoded, split_repo};

/// A kept token is good for a handle with at least this many seconds left
/// (the port's ten minutes).
pub(crate) const TOKEN_LEFT: u32 = 600;
/// How long a mint waits, at most, for another process minting the same
/// token.
const LOCK_WAIT: u32 = 20;

/// One account's name in every spelling GitHub has for it, and whether it
/// is an App's: `name[bot]` and `name` are one account, case aside.
pub(crate) fn login(spelling: &str) -> (Login, bool) {
    let lower = spelling.trim().to_ascii_lowercase();
    match lower.strip_suffix("[bot]") {
        Some(name) => (Login::new(name), true),
        None => (Login::new(lower), false),
    }
}

/// The permissions a token of `scope` is minted with, None for every
/// permission of the installation. A scope this copy does not know is no
/// grant: `Err`.
fn permissions(scope: Scope) -> Result<Option<&'static [(&'static str, &'static str)]>, Outcome> {
    Ok(match scope {
        Scope::Full => None,
        Scope::Cycle | Scope::CycleMerge => Some(&[
            ("contents", "write"),
            ("issues", "write"),
            ("pull_requests", "write"),
            ("metadata", "read"),
        ]),
        Scope::Session => Some(&[
            ("contents", "write"),
            ("pull_requests", "write"),
            ("issues", "read"),
            ("metadata", "read"),
        ]),
        Scope::Read => Some(&[
            ("contents", "read"),
            ("issues", "read"),
            ("pull_requests", "read"),
            ("metadata", "read"),
        ]),
        Scope::Files => Some(&[("contents", "read")]),
        Scope::Agent => Some(&[
            ("issues", "write"),
            ("pull_requests", "write"),
            ("contents", "read"),
            ("metadata", "read"),
        ]),
        _ => return Err(Outcome::Forbidden),
    })
}

/// Whether a token of scope `own` may answer for `asked`: a full token for
/// any scope this copy knows, any other for itself alone.
fn covers(own: Scope, asked: Scope) -> bool {
    if permissions(asked).is_err() {
        return false;
    }
    own == Scope::Full || own == asked
}

/// The body of a mint over the repositories `names`.
fn mint_body(names: &[String], scope: Scope) -> Result<String, Outcome> {
    let mut body = serde_json::json!({ "repositories": names });
    if let Some(p) = permissions(scope)? {
        let map: serde_json::Map<String, serde_json::Value> = p
            .iter()
            .map(|(k, v)| ((*k).to_owned(), serde_json::Value::from(*v)))
            .collect();
        body["permissions"] = serde_json::Value::Object(map);
    }
    Ok(body.to_string())
}

/// The `Account` of one of GitHub's spellings of a login, its account
/// type as GitHub names it (REST's `type`, GraphQL's `__typename`), its id
/// (REST's `id`, GraphQL's `databaseId`, never the node id), and `bot`,
/// the user id of the App's bot account if the site knows it.
///
/// The account is `Ours` only when GitHub types it `Bot` and its id is
/// `bot`, tehas's one rule (#3028): the login decides nothing, so an App
/// renamed since keeps its account, and an organisation, a person, a
/// mannequin or an untyped account holding the App's login is never ours.
/// With no `bot` known, or one of 0, no account is `Ours`. Otherwise a
/// login spelled as an App's is a bot's whatever the type says; an
/// organisation, or a type GitHub has not named, is `Unknown`.
pub(crate) fn account_of(
    spelling: &str,
    kind: Option<&str>,
    id: Option<u64>,
    bot: Option<u64>,
) -> Account {
    let (name, spelled_bot) = login(spelling);
    let ours =
        matches!((kind, id, bot), (Some("Bot"), Some(id), Some(bot)) if id == bot && bot != 0);
    let kind = match (ours, spelled_bot, kind) {
        (true, _, _) => AccountKind::Ours,
        (_, true, _) | (_, _, Some("Bot")) => AccountKind::Bot,
        (_, _, Some("User")) => AccountKind::Person,
        _ => AccountKind::Unknown,
    };
    let mut account = Account::new(Realm::CodeHost, name, kind);
    account.id = id.map(|n| AccountId::new(n.to_string()));
    account
}

#[derive(Deserialize)]
struct User {
    login: String,
    #[serde(default)]
    id: Option<u64>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

impl Handle {
    /// The installation of the App on this project's owner: kept as the
    /// site's `Grant`, or looked up as the App and kept.
    fn installation(&mut self) -> Result<u64, Outcome> {
        let shared = std::sync::Arc::clone(&self.shared);
        if let Some(n) = shared
            .tokens
            .fact(&shared.site, Kept::Grant)
            .and_then(|f| f.parse().ok())
        {
            return Ok(n);
        }
        let Some(app) = &shared.app else {
            return Err(Outcome::SignedOut);
        };
        let mut ask = Ask::new(
            Method::GET,
            format!("/repos/{}/{}/installation", shared.owner, shared.name),
        );
        ask.token = Some(Shared::jwt(app)?);
        let answer = self.exchange(Asked::App, ask, &Shared::app_holder(app))?;
        outcome::of(&answer, Asked::App, net::now())?;
        let n = crate::app::installation_answer(&answer.body)
            .map_err(|_| Outcome::Unread(tehas_ports::Unread::Malformed))?;
        // A fact not kept costs one look-up next time, never a wrong answer.
        let _kept = shared
            .tokens
            .keep_fact(&shared.site, Kept::Grant, &n.to_string());
        Ok(n)
    }

    /// A kept token of `covers` and `scope`, or one minted over `names`
    /// and kept. Nothing is kept of a mint GitHub refused.
    fn token_of(
        &mut self,
        covers: &Covers,
        scope: Scope,
        names: &[String],
    ) -> Result<Token, Outcome> {
        let shared = std::sync::Arc::clone(&self.shared);
        let tokens: &dyn TokenStore = shared.tokens.as_ref();
        if let Some(t) = tokens.kept(covers, scope, TOKEN_LEFT) {
            return Ok(t);
        }
        let Some(app) = &shared.app else {
            return Err(Outcome::SignedOut);
        };
        let body = mint_body(names, scope)?;
        // A pass waits on another's mint no longer than it has left, so a
        // slow mint elsewhere never holds it past its deadline.
        let left = self
            .deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_secs();
        let wait = LOCK_WAIT.min(u32::try_from(left).unwrap_or(u32::MAX));
        let Some(_minting) = tokens.lock(covers, scope, wait) else {
            return Err(Outcome::Unavailable {
                why: tehas_ports::Passing::Timeout,
                sent: tehas_ports::Sent::No,
            });
        };
        // Another process may have minted it while this one waited.
        if let Some(t) = tokens.kept(covers, scope, TOKEN_LEFT) {
            return Ok(t);
        }
        let installation = self.installation()?;
        let mut ask = Ask::new(Method::POST, crate::app::access_tokens_path(installation));
        ask.body = Some(body);
        ask.token = Some(Shared::jwt(app)?);
        let answer = self.exchange(Asked::App, ask, &Shared::app_holder(app))?;
        if answer.status == 422 {
            return Err(Outcome::Forbidden);
        }
        if let Err(o) = outcome::of(&answer, Asked::App, net::now()) {
            if o == Outcome::NotFound {
                // The installation is gone: look it up again next time.
                let _dropped = tokens.forget(&Covers::Site(shared.site.clone()), None);
            }
            return Err(o);
        }
        let minted = crate::app::installation_token(&answer.body)
            .map_err(|_| Outcome::Unread(tehas_ports::Unread::Malformed))?;
        let until = minted
            .expires()
            .map_err(|_| Outcome::Unread(tehas_ports::Unread::Malformed))?;
        let token = Token::new(
            Secret::new(minted.value),
            At::new(i64::try_from(until).unwrap_or(i64::MAX)),
        );
        // A token that cannot be kept is given once, kept nowhere.
        let _kept = tokens.keep(covers, scope, &token);
        Ok(token)
    }

    fn of_actor(&mut self, scope: Scope) -> Result<Token, Outcome> {
        match self.cred.clone() {
            Cred::Given(key, token, own) => {
                if token.until.secs() <= net::now() {
                    self.shared.signed_out(&key);
                    Err(Outcome::SignedOut)
                } else if covers(own, scope) {
                    Ok(token)
                } else {
                    Err(Outcome::Forbidden)
                }
            }
            Cred::Ours(own) if covers(own, scope) => {
                let covers = Covers::Site(self.shared.site.clone());
                let names = [self.shared.name.clone()];
                self.token_of(&covers, scope, &names)
            }
            _ => Err(Outcome::Forbidden),
        }
    }

    fn over_set(&mut self, scope: Scope, projects: &[ProjectName]) -> Result<Token, Outcome> {
        let Cred::Ours(own) = self.cred.clone() else {
            return Err(Outcome::Forbidden);
        };
        let shared = std::sync::Arc::clone(&self.shared);
        let mine = format!("{}/{}", shared.owner, shared.name);
        if !covers(own, scope) || !projects.iter().any(|p| p.as_str() == mine) {
            return Err(Outcome::Forbidden);
        }
        // One installation is one owner's: a project of another owner is
        // outside the grant before any request.
        let mut names = Vec::new();
        for p in projects {
            match split_repo(p.as_str()) {
                Ok((owner, name)) if owner == shared.owner => names.push(name.to_owned()),
                _ => return Err(Outcome::Forbidden),
            }
        }
        names.sort();
        names.dedup();
        let installation = self.installation()?;
        let covers = Covers::projects(GrantId::new(installation.to_string()), projects.to_vec())
            .map_err(|_| Outcome::Forbidden)?;
        self.token_of(&covers, scope, &names)
    }

    /// The App's login as GitHub gives it now, read as the App and kept.
    /// A keyless site cannot read it: `Refused(Unsupported)`.
    fn fresh_app_login(&mut self) -> Result<String, Outcome> {
        let shared = std::sync::Arc::clone(&self.shared);
        let Some(app) = &shared.app else {
            return Err(Outcome::Refused(Refusal::Unsupported));
        };
        let mut ask = Ask::new(Method::GET, "/app");
        ask.token = Some(Shared::jwt(app)?);
        let answer = self.exchange(Asked::App, ask, &Shared::app_holder(app))?;
        outcome::of(&answer, Asked::App, net::now())?;
        let login = crate::app::login_answer(&answer.body)
            .map_err(|_| Outcome::Unread(tehas_ports::Unread::Malformed))?;
        // A fact not kept costs one read next time, never a wrong answer.
        let _kept = shared.tokens.keep_fact(&shared.site, Kept::Me, &login);
        Ok(login)
    }

    /// The factory's account: the App's bot account, `<slug>[bot]`, read
    /// from GitHub as the handle's actor, so its type and id are GitHub's.
    /// `Ours` by `account_of`'s rule.
    ///
    /// The kept login is only a cache: nothing tells the store of a
    /// rename, and an App's old name can pass to another App. So with no
    /// bot id known, a keyed site reads its login fresh from `/app`, and
    /// only a fresh login teaches the site an id. A kept login GitHub no
    /// longer answers as the factory's (not found, another login, or a bot
    /// of another id) is read fresh once, and the read asked again.
    fn me_of_app(&mut self) -> Result<Account, Outcome> {
        let shared = std::sync::Arc::clone(&self.shared);
        let keyed = shared.app.is_some();
        let kept = shared
            .tokens
            .fact(&shared.site, Kept::Me)
            .filter(|_| !keyed || shared.bot().is_some());
        let Some(kept) = kept else {
            let fresh = self.fresh_app_login()?;
            return self.bot_account(&fresh, true);
        };
        match self.bot_account(&kept, false) {
            Err(Outcome::NotFound | Outcome::Unread(tehas_ports::Unread::Inconsistent))
                if keyed =>
            {
                let fresh = self.fresh_app_login()?;
                self.bot_account(&fresh, true)
            }
            other => other,
        }
    }

    /// The bot account of the App's login `app_login`. A bot of another
    /// id than the site knows is `Unread(Inconsistent)`: a wrong id given,
    /// or a login now another App's, shows at the first `me`. The id read
    /// is kept as the bot account's only when the login is `fresh` and the
    /// site knows none.
    fn bot_account(&mut self, app_login: &str, fresh: bool) -> Result<Account, Outcome> {
        let (name, _) = login(app_login);
        let path = format!("/users/{}", encoded(&format!("{}[bot]", name.as_str())));
        let someone: accounts::Someone = self.rest_read(path)?;
        // GitHub answers the login asked; any other is not that account.
        if login(&someone.login).0 != name {
            return Err(Outcome::Unread(tehas_ports::Unread::Inconsistent));
        }
        if someone.kind == "Bot" {
            match self.shared.bot() {
                Some(bot) if bot != someone.id => {
                    return Err(Outcome::Unread(tehas_ports::Unread::Inconsistent));
                }
                None if fresh => self.shared.learn_bot(someone.id),
                _ => {}
            }
        }
        Ok(account_of(
            &someone.login,
            Some(&someone.kind),
            Some(someone.id),
            self.shared.bot(),
        ))
    }

    fn me_of_actor(&mut self) -> Result<Account, Outcome> {
        let shared = std::sync::Arc::clone(&self.shared);
        match self.cred.clone() {
            Cred::Ours(_) | Cred::Given(..) => self.me_of_app(),
            Cred::Person(key, secret) => {
                let mut ask = Ask::new(Method::GET, "/user");
                ask.token = Some(secret.clone());
                let holder = self.person_holder(&key);
                let answer = self.exchange(Asked::Read, ask, &holder)?;
                if let Err(o) = outcome::of(&answer, Asked::Read, net::now()) {
                    if o == Outcome::SignedOut {
                        shared.keyring.refused(&key, secret.expose());
                    }
                    return Err(o);
                }
                let user: User = read(&answer.body)?;
                Ok(account_of(
                    &user.login,
                    user.kind.as_deref(),
                    user.id,
                    shared.bot(),
                ))
            }
            // The operator's account is not asked by any tool yet.
            Cred::Operator(_) | Cred::Deploy(_) | Cred::Anonymous => {
                Err(Outcome::Refused(Refusal::Unsupported))
            }
        }
    }

    /// A read a later slice brings: past the deadline a timeout, as any
    /// call, else `Refused(Unsupported)`, which fails closed.
    pub(super) fn not_yet<T>(&mut self) -> Result<T, Outcome> {
        let answer = self
            .within()
            .and(Err(Outcome::Refused(Refusal::Unsupported)));
        self.answered(answer)
    }

    /// `answer`, its outcome counted for the pass's report when it failed.
    pub(super) fn answered<T>(&mut self, answer: Result<T, Outcome>) -> Result<T, Outcome> {
        if let Err(o) = &answer {
            self.report(o);
        }
        answer
    }
}

impl Identity for Handle {
    fn me(&mut self) -> tehas_ports::Got<Account> {
        let answer = self.within().and_then(|()| self.me_of_actor());
        self.answered(answer)
    }

    /// The account read, then its permission on the project, folded by
    /// `standing_of`: two REST calls; one for an organisation or an App's
    /// account, which hold no standing of their own; three when the
    /// permission read finds nothing.
    fn standing(&mut self, who: &AccountId) -> tehas_ports::Got<Standing> {
        let answer = self.within().and_then(|()| self.standing_on(who));
        self.answered(answer)
    }

    /// One REST call.
    fn account(&mut self, who: &AccountId) -> tehas_ports::Got<Account> {
        let answer = self.within().and_then(|()| self.account_of_id(who));
        self.answered(answer)
    }

    /// One REST call; two for an App's account asked by its bare name.
    fn account_by_login(&mut self, login: &Login) -> tehas_ports::Got<Account> {
        let answer = self.within().and_then(|()| self.account_of_login(login));
        self.answered(answer)
    }

    /// One REST call; two for an App's account asked by its bare name.
    fn is_organisation(&mut self, name: &Login) -> tehas_ports::Got<bool> {
        let answer = self.within().and_then(|()| self.organisation(name));
        self.answered(answer)
    }

    /// The account read, then GitHub's assignees check: two REST calls;
    /// four when the check finds nothing (the account and the project read
    /// again, so a rename or a project not seen is never a "no").
    fn assignable(&mut self, who: &AccountId) -> tehas_ports::Got<bool> {
        let answer = self.within().and_then(|()| self.may_be_assigned(who));
        self.answered(answer)
    }

    fn token(&mut self, scope: Scope) -> tehas_ports::Got<Token> {
        let answer = self.within().and_then(|()| self.of_actor(scope));
        self.answered(answer)
    }

    fn token_over(&mut self, scope: Scope, projects: &[ProjectName]) -> tehas_ports::Got<Token> {
        let answer = self.within().and_then(|()| self.over_set(scope, projects));
        self.answered(answer)
    }

    /// GitHub's authorize page for the site's sign-in client, carrying
    /// `state` and coming back to the site's callback. With no client no
    /// sign-in can finish, so the port's contract answers
    /// `Refused(Unsupported)`. No request.
    fn sign_in_link(&self, state: &SignInState) -> tehas_ports::Got<WebLink> {
        let Some(client) = &self.shared.sign_in else {
            return Err(Outcome::Refused(Refusal::Unsupported));
        };
        WebLink::new(format!(
            "{}/login/oauth/authorize?client_id={}&redirect_uri={}&state={}&allow_signup=false",
            client.web.trim_end_matches('/'),
            encoded(&client.id),
            encoded(&client.callback),
            encoded(state.as_str())
        ))
        .map_err(|_| Outcome::Refused(Refusal::Invalid))
    }

    /// The code of a finished sign-in traded for the person's user token,
    /// then their account read with it (I4 slice 20a). The client's secret
    /// goes in the exchange's body alone, and the code and the token never
    /// into an outcome or a recording.
    fn signed_in(&mut self, code: &SignInCode) -> tehas_ports::Got<(Account, Secret)> {
        let answer = self.within().and_then(|()| self.sign_in_exchange(code));
        self.answered(answer)
    }
}

/// What GitHub's web flow answers a code's exchange: a token, or an error
/// named in a 200.
#[derive(Deserialize)]
struct Exchanged {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

impl Handle {
    /// `signed_in`'s two requests: the code for the token at the sign-in
    /// client's web root, then `/user` with that token.
    fn sign_in_exchange(&mut self, code: &SignInCode) -> Result<(Account, Secret), Outcome> {
        let shared = std::sync::Arc::clone(&self.shared);
        let Some(client) = &shared.sign_in else {
            return Err(Outcome::Refused(Refusal::Unsupported));
        };
        let code = code.as_str();
        if code.is_empty()
            || !code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(Outcome::Refused(Refusal::Invalid));
        }
        shared.wire.secret(code);
        shared.wire.secret(client.secret.expose());
        let mut ask = Ask::new(
            Method::POST,
            format!(
                "{}/login/oauth/access_token",
                client.exchange.trim_end_matches('/')
            ),
        );
        ask.accept = Some("application/json");
        ask.body = Some(
            serde_json::json!({
                "client_id": client.id,
                "client_secret": client.secret.expose(),
                "code": code,
            })
            .to_string(),
        );
        let anonymous = Holder::Anonymous(HolderId::new("sign-in"));
        let answer = self.exchange(Asked::Write, ask, &anonymous)?;
        outcome::of(&answer, Asked::Write, net::now())?;
        let exchanged: Exchanged = serde_json::from_slice(&answer.body)
            .map_err(|_| Outcome::Unread(tehas_ports::Unread::Malformed))?;
        let token = match (exchanged.access_token, exchanged.error) {
            (Some(t), None) if !t.is_empty() => Secret::new(t),
            // A code used, past its time or not this client's: no sign-in.
            (_, Some(_)) => return Err(Outcome::Refused(Refusal::Invalid)),
            _ => return Err(Outcome::Unread(tehas_ports::Unread::Malformed)),
        };
        shared.wire.secret(token.expose());
        let mut ask = Ask::new(Method::GET, "/user");
        ask.token = Some(token.clone());
        let answer = self.exchange(Asked::Read, ask, &anonymous)?;
        outcome::of(&answer, Asked::Read, net::now())?;
        let user: User = serde_json::from_slice(&answer.body)
            .map_err(|_| Outcome::Unread(tehas_ports::Unread::Malformed))?;
        let account = account_of(&user.login, user.kind.as_deref(), user.id, shared.bot());
        Ok((account, token))
    }
}
