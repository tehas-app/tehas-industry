//! The identity reads of other accounts: an account by its id or by its
//! login, whether a name is an organisation, whether an account can be
//! assigned, and its standing on the project, by the one rule of who may
//! act (`standing_of`).
//!
//! An account's id is GitHub's `id` of it, in decimal: the ids are the
//! adapter's own (ports answer 4). A login is read from GitHub each time an
//! id is asked about, and a read of several requests holds the id to the
//! same login throughout: an account renamed between them is
//! `Unread(Inconsistent)`, never an answer about another account.

use serde::Deserialize;
use tehas_ports::{Account, AccountId, Login, Outcome, Refusal, Standing, Unread};

use super::super::site::{Cred, Handle};
use super::{account_of, login};
use crate::encoded;

/// GitHub's REST answer for one account.
#[derive(Deserialize)]
pub(super) struct Someone {
    pub(super) login: String,
    pub(super) id: u64,
    #[serde(rename = "type")]
    pub(super) kind: String,
}

/// What GitHub calls an organisation's account.
const ORGANISATION: &str = "Organization";
/// What GitHub calls a person's account.
const PERSON: &str = "User";

/// GitHub's answer for an account's permission on a repository.
#[derive(Deserialize)]
struct Permission {
    /// The legacy word: `admin`, `write`, `read` or `none`.
    #[serde(default)]
    permission: Option<String>,
    /// The role: a base role, or a custom one's name. Missing and null are
    /// one: no role named.
    #[serde(default)]
    role_name: Option<String>,
    user: PermissionOf,
}

#[derive(Deserialize)]
struct PermissionOf {
    id: u64,
}

/// Who may act, as one rule: GitHub's `role_name` first, its legacy
/// `permission` word only when `role_name` is missing or null.
///
/// GitHub's own answers agree: the legacy word is the role folded, maintain
/// into `write` and triage into `read`. A base role is its own level when
/// no word comes, and no higher than the word allows when one does (`admin`
/// allows Admin, `write` Maintain, `read` Triage, `none` None): a role and
/// a word that disagree are an answer that cannot be read whole, so the
/// lower reading stands, never above what `role_name` says. A word outside
/// GitHub's four beside a base role is no answer to read. Any other role, a
/// custom one or an empty one, is never above `Read`, whatever the word
/// says: `Read` when the word is `admin`, `write` or `read`, `None` when it
/// is `none`, and no answer to read without a word or with any other word,
/// `maintain` and `triage` included, since those are roles and never
/// legacy words. The word alone is one of GitHub's four, so it never
/// answers `Maintain` or `Triage`. Every word is GitHub's
/// spelling exactly: a role in another case is no base role, so it is never
/// above `Read` either.
pub(crate) fn standing_of(
    role_name: Option<&str>,
    permission: Option<&str>,
) -> Result<Standing, Outcome> {
    let malformed = Outcome::Unread(Unread::Malformed);
    let Some(role) = role_name else {
        return match permission {
            Some("admin") => Ok(Standing::Admin),
            Some("write") => Ok(Standing::Write),
            Some("read") => Ok(Standing::Read),
            Some("none") => Ok(Standing::None),
            _ => Err(malformed),
        };
    };
    let base = match role {
        "admin" => Standing::Admin,
        "maintain" => Standing::Maintain,
        "write" => Standing::Write,
        "triage" => Standing::Triage,
        "read" => Standing::Read,
        "none" => Standing::None,
        _ => {
            return match permission {
                Some("admin" | "write" | "read") => Ok(Standing::Read),
                Some("none") => Ok(Standing::None),
                _ => Err(malformed),
            };
        }
    };
    let cap = match permission {
        None => return Ok(base),
        Some("admin") => Standing::Admin,
        Some("write") => Standing::Maintain,
        Some("read") => Standing::Triage,
        Some("none") => Standing::None,
        Some(_) => return Err(malformed),
    };
    Ok(base.min(cap))
}

/// GitHub's id in an `AccountId`, or `Refused(Invalid)` for one GitHub
/// never gives: a whole number above 0, no sign, no leading zero.
pub(crate) fn id_of(who: &AccountId) -> Result<u64, Outcome> {
    let s = who.as_str();
    match s.parse::<u64>() {
        Ok(id) if id > 0 && !s.starts_with(['0', '+']) => Ok(id),
        _ => Err(Outcome::Refused(Refusal::Invalid)),
    }
}

impl Handle {
    /// The login of GitHub's account `id` now, held to that id.
    pub(crate) fn login_of_id(&mut self, id: u64) -> Result<String, Outcome> {
        self.someone(id).map(|s| s.login)
    }

    /// The account of GitHub's `id`, held to that id.
    fn someone(&mut self, id: u64) -> Result<Someone, Outcome> {
        let someone: Someone = self.rest_read(format!("/user/{id}"))?;
        if someone.id != id {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        Ok(someone)
    }

    /// The account a login names, in either of GitHub's spellings: a
    /// login written `name[bot]` is the App's alone; a bare one is a
    /// person's or an organisation's, or else the App's of that name.
    fn named(&mut self, asked: &Login) -> Result<Someone, Outcome> {
        let (name, bot) = login(asked.as_str());
        let as_bot = format!("/users/{}", encoded(&format!("{}[bot]", name.as_str())));
        let someone: Someone = if bot {
            self.rest_read(as_bot)?
        } else {
            match self.rest_read(format!("/users/{}", encoded(name.as_str()))) {
                Err(Outcome::NotFound) => self.rest_read(as_bot)?,
                other => other?,
            }
        };
        // GitHub answers the login asked; any other is not that account.
        if login(&someone.login).0 != name {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        Ok(someone)
    }

    /// The id's login again, after a read that found nothing under it: the
    /// same login means the read's answer stands, another that the
    /// account was renamed between the two.
    fn same_login(&mut self, id: u64, was: &str) -> Result<(), Outcome> {
        let now = self.someone(id)?;
        if login(&now.login).0 == login(was).0 {
            Ok(())
        } else {
            Err(Outcome::Unread(Unread::Inconsistent))
        }
    }

    pub(super) fn account_of_id(&mut self, who: &AccountId) -> Result<Account, Outcome> {
        let id = id_of(who)?;
        let s = self.someone(id)?;
        Ok(account_of(
            &s.login,
            Some(&s.kind),
            Some(s.id),
            self.shared.bot(),
        ))
    }

    /// An organisation is no account a login gives: `NotFound`, as no
    /// account has that login.
    pub(super) fn account_of_login(&mut self, asked: &Login) -> Result<Account, Outcome> {
        let s = self.named(asked)?;
        if s.kind == ORGANISATION {
            return Err(Outcome::NotFound);
        }
        Ok(account_of(
            &s.login,
            Some(&s.kind),
            Some(s.id),
            self.shared.bot(),
        ))
    }

    pub(super) fn organisation(&mut self, name: &Login) -> Result<bool, Outcome> {
        Ok(self.named(name)?.kind == ORGANISATION)
    }

    /// GitHub's assignees check: yes when it answers, no when it finds
    /// nothing under a login that held for the whole read on a project
    /// this handle can see; `NotFound` when it cannot see the project.
    pub(super) fn may_be_assigned(&mut self, who: &AccountId) -> Result<bool, Outcome> {
        if matches!(self.cred, Cred::Anonymous) {
            return Err(Outcome::Forbidden);
        }
        let id = id_of(who)?;
        let s = self.someone(id)?;
        let path = format!(
            "/repos/{}/{}/assignees/{}",
            self.shared.owner,
            self.shared.name,
            encoded(&s.login)
        );
        match self.rest_get(path) {
            Ok(_) => Ok(true),
            Err(Outcome::NotFound) => {
                self.same_login(id, &s.login)?;
                // GitHub answers 404 too for a project this actor cannot
                // see: that is no "no", it is `NotFound`.
                let project = format!("/repos/{}/{}", self.shared.owner, self.shared.name);
                self.rest_get(project).map(|_| false)
            }
            Err(o) => Err(o),
        }
    }

    /// The account's standing on the project, by `standing_of`. An
    /// organisation holds none of its own, nor does an App's account,
    /// which is no collaborator: its access is its installation's. GitHub
    /// answers an account with no access on the project `none`; a
    /// permission read that finds nothing is a failure, never `None`:
    /// `NotFound` under a login that held for the whole read (a project
    /// this actor cannot see), else `Unread(Inconsistent)`.
    pub(super) fn standing_on(&mut self, who: &AccountId) -> Result<Standing, Outcome> {
        if matches!(self.cred, Cred::Anonymous) {
            return Err(Outcome::Forbidden);
        }
        let id = id_of(who)?;
        let s = self.someone(id)?;
        match s.kind.as_str() {
            PERSON => {}
            ORGANISATION | "Bot" => return Ok(Standing::None),
            _ => return Err(Outcome::Unread(Unread::Malformed)),
        }
        let path = format!(
            "/repos/{}/{}/collaborators/{}/permission",
            self.shared.owner,
            self.shared.name,
            encoded(&s.login)
        );
        let p: Permission = match self.rest_read(path) {
            Ok(p) => p,
            Err(Outcome::NotFound) => {
                return self.same_login(id, &s.login).and(Err(Outcome::NotFound));
            }
            Err(o) => return Err(o),
        };
        if p.user.id != id {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        standing_of(p.role_name.as_deref(), p.permission.as_deref())
    }
}
