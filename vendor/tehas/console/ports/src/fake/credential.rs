//! The credential port over the `World`: the rows a world holds for the
//! App and its codes, and `impl Credentials for FakeSite` over them.
//! Every world starts with the tables empty and fills them only as its
//! builders seed them; a mint answers a fresh token of a fixed shape,
//! an exchange code works once, and a refusal is made where a site
//! would make one, before any request.

use crate::fake::site::{FakeSite, TOKEN_LIFE};
use crate::fake::state::lock;
use crate::fake::world::World;
use crate::{
    AppFacts, AppMade, Client, Credentials, Got, Login, Minted, Outcome, Passing, PortName,
    ProjectId, ProjectName, Realm, Report, Reports, Scope, Secret, Sent, SetupCode, SignInCode,
    SignedIn, Token, WebLink,
};

/// The fixed key text `app_made` hands back: it begins as a key begins
/// and is none. A program under test can carry it where a real key
/// would go without holding a secret.
pub const FAKE_KEY: &str = "-----BEGIN FAKE PRIVATE KEY-----";
/// The fixed App text `app_made` hands back.
pub const FAKE_APP: &str = "fake-app";
/// The fixed client id `app_made` hands back with its secret.
pub const FAKE_CLIENT: &str = "fake-client";

/// What a world holds for the credential port. Made with a world and
/// empty; the world's builders seed it and the port reads it.
#[derive(Debug, Default)]
pub(crate) struct CredRows {
    /// The App: its account's login and the permissions it holds, each
    /// with its level, in the site's words. `None`: the site does not
    /// know an App.
    pub app: Option<(String, Vec<(String, String)>)>,
    /// Each project the App is installed on, with the id the site gives
    /// it there.
    pub installs: Vec<(ProjectName, ProjectId)>,
    /// Each finished sign-in: the code, the login it hands back, and
    /// whether it was spent.
    pub codes: Vec<(SignInCode, String, bool)>,
    /// Each setup code the page handed out, and whether it was spent.
    pub setup: Vec<(SetupCode, bool)>,
    /// Each scope whose grant `lose_grant` took away.
    pub lost_grants: Vec<Scope>,
    /// Each permission `lose_permission` took away.
    pub lost_permissions: Vec<String>,
    /// Each token minted, by scope and project, oldest first.
    pub minted: Vec<(Scope, ProjectName)>,
    /// How many person tokens were handed out, so their texts count.
    pub issued: u64,
    /// The credential outcomes the site answered, for `take_reports`.
    pub reports: Vec<Report>,
}

/// A minted token's scope, in the word its text carries.
fn scope_word(scope: Scope) -> &'static str {
    match scope {
        Scope::Full => "full",
        Scope::Cycle => "cycle",
        Scope::CycleMerge => "cycle-merge",
        Scope::Session => "session",
        Scope::Read => "read",
        Scope::Files => "files",
        Scope::Agent => "agent",
        _ => "unknown",
    }
}

/// Record one outcome of a credential call, each kind once with its
/// count, as a handle folds its reports.
fn report(rows: &mut CredRows, outcome: Outcome) {
    if let Some(r) = rows
        .reports
        .iter_mut()
        .find(|r| r.outcome == outcome && r.port == PortName::Identity)
    {
        r.calls += 1;
    } else {
        rows.reports.push(Report {
            port: PortName::Identity,
            outcome,
            calls: 1,
        });
    }
}

/// A token of the fake: the fixed text, good for an hour of the world's
/// clock.
fn token(text: String, now: crate::At) -> Token {
    Token::new(Secret::new(text), crate::At::new(now.secs() + TOKEN_LIFE))
}

/// One credential call over the world: count it as a request, run it,
/// and fold its outcome into the site's reports.
fn ask<T>(world: &World, actor: crate::Actor, f: impl FnOnce(&World) -> Got<T>) -> Got<T> {
    world.lock().sent.push(actor);
    let answer = f(world);
    if let Err(o) = &answer {
        report(&mut lock(&world.credential), o.clone());
    }
    answer
}

impl Credentials for FakeSite {
    /// The rows the world holds: the App's login and grants, the
    /// projects of its installations, and this project among them.
    fn app(&mut self) -> Got<AppFacts> {
        let world = self.world().clone();
        ask(&world, crate::Actor::Ours(Scope::Full), |w| {
            let rows = lock(&w.credential);
            let Some((login, grants)) = rows.app.clone() else {
                return Err(Outcome::NotFound);
            };
            let grants = grants
                .into_iter()
                .filter(|(permission, _)| !rows.lost_permissions.contains(permission))
                .collect();
            let on = rows
                .installs
                .iter()
                .map(|(project, _)| Login::new(project.as_str()))
                .collect();
            let here = rows
                .installs
                .iter()
                .any(|(project, _)| *project == w.project());
            let mut facts = AppFacts::new(w.account(&login, Realm::CodeHost), grants, on);
            facts.here = here;
            Ok(facts)
        })
    }

    /// Whether the world holds the name as an organisation.
    fn is_group(&mut self, name: &Login) -> Got<bool> {
        let world = self.world().clone();
        ask(&world, crate::Actor::Ours(Scope::Full), |w| {
            let s = w.lock();
            let account = s
                .accounts
                .iter()
                .find(|a| a.login == name.as_str())
                .ok_or(Outcome::NotFound)?;
            Ok(account.organisation)
        })
    }

    /// A fresh token of the App for this project and this scope alone:
    /// `fake-<scope>-<project>-<n>`, good for an hour. A project the
    /// App is not installed on is `NotFound` and a scope whose grant is
    /// lost is `Forbidden`, each refused before any request.
    fn mint(&mut self, scope: Scope) -> Got<Minted> {
        let world = self.world().clone();
        let project = world.project();
        let (refusal, id) = {
            let rows = lock(&world.credential);
            match rows.installs.iter().find(|(p, _)| *p == project) {
                None => (Some(Outcome::NotFound), None),
                Some((_, id)) if rows.lost_grants.contains(&scope) => {
                    (Some(Outcome::Forbidden), None)
                }
                Some((_, id)) => (None, Some(id.clone())),
            }
        };
        if let Some(o) = refusal {
            report(&mut lock(&world.credential), o.clone());
            return Err(o);
        }
        let id = id.expect("the installed project's id");
        ask(&world, crate::Actor::Ours(scope), |w| {
            let mut rows = lock(&w.credential);
            let n = rows.minted.len() + 1;
            rows.minted.push((scope, project.clone()));
            Ok(Minted::new(
                token(
                    format!("fake-{}-{}-{n}", scope_word(scope), project.as_str()),
                    w.now(),
                ),
                scope,
                project.clone(),
                id,
            ))
        })
    }

    /// The person a code stands for, and a fresh token for their
    /// keyring. A code never handed out is `Forbidden`; one already
    /// spent, here or away from the world, is `Unavailable` with the
    /// exchange maybe sent.
    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn> {
        let world = self.world().clone();
        ask(&world, crate::Actor::Ours(Scope::Full), |w| {
            let _ = back;
            let mut rows = lock(&w.credential);
            let Some(at) = rows.codes.iter().position(|(c, _, _)| c == code) else {
                return Err(Outcome::Forbidden);
            };
            if rows.codes[at].2 {
                return Err(Outcome::Unavailable {
                    why: Passing::Timeout,
                    sent: Sent::Maybe,
                });
            }
            rows.codes[at].2 = true;
            let login = rows.codes[at].1.clone();
            rows.issued += 1;
            let account = w.lock().account(&login, Realm::CodeHost);
            Ok(SignedIn::new(
                account,
                token(format!("fake-person-{login}-{}", rows.issued), w.now()),
            ))
        })
    }

    /// The fixed credentials of a new App, once per setup code. A code
    /// never handed out, or spent, is `Forbidden`.
    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade> {
        let world = self.world().clone();
        ask(&world, crate::Actor::Ours(Scope::Full), |w| {
            let mut rows = lock(&w.credential);
            let Some(at) = rows.setup.iter().position(|(c, _)| c == code) else {
                return Err(Outcome::Forbidden);
            };
            if rows.setup[at].1 {
                return Err(Outcome::Forbidden);
            }
            rows.setup[at].1 = true;
            let mut made = AppMade::new(
                FAKE_APP.to_string(),
                Login::new(FAKE_APP),
                Secret::new(FAKE_KEY),
            );
            made.client = Some(Client::new(
                FAKE_CLIENT.to_string(),
                Secret::new(format!("{FAKE_CLIENT}-secret")),
            ));
            Ok(made)
        })
    }
}

impl Reports for FakeSite {
    /// The credential outcomes the site answered since the last take.
    /// The handles report for themselves; the site holds only what the
    /// credential port answered.
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        Ok(std::mem::take(&mut lock(&self.world().credential).reports))
    }
}
