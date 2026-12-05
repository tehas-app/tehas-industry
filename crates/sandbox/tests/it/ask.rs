//! Asking GitHub, as the factory's acting App with reads only, what a
//! login may do on a factory's product repository (#1845), on tehas's fake
//! site: each connection asks again, and any failure to read the answer is
//! an answer that lets no one in.

use sandbox::{Answer, Entry, Why, ask, enter};
use tehas_ports::fake::{FakeSite, Fault, Faulty, IdentityOp, Op, World};
use tehas_ports::{
    Account, AccountId, AccountKind, Actor, Caller, Got, Identity, Login, Outcome, ProjectName,
    Realm, Refusal, Report, Reports, Scope, Secret, SignInCode, SignInState, Site, Standing, Token,
    WebLink,
};

const CALLER: Caller = Caller::new("sandbox.enter");

/// The App's identity handle on the product repository of `site`.
fn app(site: &dyn Site) -> Box<dyn Identity + Send> {
    site.identity(&Actor::Ours(Scope::Read), CALLER)
        .expect("the App's handle")
}

fn open() -> Vec<String> {
    vec!["acme-web".to_owned()]
}

/// The App's handle, with the site's answers changed where the fake site
/// cannot change them: the account a login names, and the standing.
struct Changed {
    inner: Box<dyn Identity + Send>,
    account: fn(Account) -> Account,
    standing: Option<Outcome>,
}

impl Reports for Changed {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Identity for Changed {
    fn me(&mut self) -> Got<Account> {
        self.inner.me()
    }
    fn standing(&mut self, who: &AccountId) -> Got<Standing> {
        match self.standing.clone() {
            Some(outcome) => Err(outcome),
            None => self.inner.standing(who),
        }
    }
    fn account(&mut self, who: &AccountId) -> Got<Account> {
        self.inner.account(who)
    }
    fn account_by_login(&mut self, login: &Login) -> Got<Account> {
        self.inner.account_by_login(login).map(self.account)
    }
    fn is_organisation(&mut self, name: &Login) -> Got<bool> {
        self.inner.is_organisation(name)
    }
    fn assignable(&mut self, who: &AccountId) -> Got<bool> {
        self.inner.assignable(who)
    }
    fn token(&mut self, scope: Scope) -> Got<Token> {
        self.inner.token(scope)
    }
    fn token_over(&mut self, scope: Scope, projects: &[ProjectName]) -> Got<Token> {
        self.inner.token_over(scope, projects)
    }
    fn sign_in_link(&self, state: &SignInState) -> Got<WebLink> {
        self.inner.sign_in_link(state)
    }
    fn signed_in(&mut self, code: &SignInCode) -> Got<(Account, Secret)> {
        self.inner.signed_in(code)
    }
}

/// What `ask` answers for octo-person, an admin, with the site's answers
/// changed.
fn changed(account: fn(Account) -> Account, standing: Option<Outcome>) -> Answer {
    let world = World::new().with_account("octo-person", AccountKind::Person, Standing::Admin);
    let site = FakeSite::new(&world);
    let mut who = Changed {
        inner: app(&site),
        account,
        standing,
    };
    ask(&mut who, "octo-person")
}

#[test]
fn a_person_with_write_permission_enters() {
    for standing in [Standing::Write, Standing::Maintain, Standing::Admin] {
        let world = World::new().with_account("octo-person", AccountKind::Person, standing);
        let site = FakeSite::new(&world);
        let answer = ask(app(&site).as_mut(), "octo-person");
        assert_eq!(
            answer,
            Answer::Read {
                login: "octo-person".to_owned(),
                kind: AccountKind::Person,
                standing,
            }
        );
        assert_eq!(
            enter("octo-person", "acme-web", &open(), &answer),
            Entry::In
        );
    }
}

#[test]
fn a_login_in_another_case_is_asked_as_the_same_account() {
    let world = World::new().with_account("octo-person", AccountKind::Person, Standing::Write);
    let site = FakeSite::new(&world);
    let answer = ask(app(&site).as_mut(), "Octo-Person");
    assert_eq!(
        enter("Octo-Person", "acme-web", &open(), &answer),
        Entry::In
    );
}

#[test]
fn read_only_access_is_not_let_in() {
    for standing in [Standing::None, Standing::Read, Standing::Triage] {
        let world = World::new().with_account("octo-person", AccountKind::Person, standing);
        let site = FakeSite::new(&world);
        let answer = ask(app(&site).as_mut(), "octo-person");
        assert_eq!(
            enter("octo-person", "acme-web", &open(), &answer),
            Entry::Out(Why::Below(standing))
        );
    }
}

#[test]
fn a_login_with_no_account_is_out() {
    let world = World::new();
    let site = FakeSite::new(&world);
    let answer = ask(app(&site).as_mut(), "nobody-here");
    assert_eq!(answer, Answer::NoAccount);
    assert_eq!(
        enter("nobody-here", "acme-web", &open(), &answer),
        Entry::Out(Why::NoAccount)
    );
}

#[test]
fn an_apps_account_is_out_whatever_its_standing() {
    let world = World::new().with_account("helper", AccountKind::Bot, Standing::Admin);
    let site = FakeSite::new(&world);
    let answer = ask(app(&site).as_mut(), "helper");
    assert_eq!(
        enter("helper", "acme-web", &open(), &answer),
        Entry::Out(Why::NotAPerson)
    );
}

#[test]
fn a_person_taken_off_the_repository_is_out_at_the_next_connection() {
    let world = World::new().with_account("octo-person", AccountKind::Person, Standing::Write);
    let site = FakeSite::new(&world);
    let first = ask(app(&site).as_mut(), "octo-person");
    assert_eq!(enter("octo-person", "acme-web", &open(), &first), Entry::In);
    // Same world, the person's access taken away between two connections.
    let _ = world
        .clone()
        .with_account("octo-person", AccountKind::Person, Standing::Read);
    let next = ask(app(&site).as_mut(), "octo-person");
    assert_eq!(
        enter("octo-person", "acme-web", &open(), &next),
        Entry::Out(Why::Below(Standing::Read))
    );
}

#[test]
fn any_failure_to_read_the_answer_lets_no_one_in() {
    let faults = [
        Fault::Timeout,
        Fault::TimeoutMaybe { applied: false },
        Fault::Unreachable,
        Fault::Server { applied: false },
        Fault::Broken,
        Fault::SignedOut,
        Fault::Forbidden,
        Fault::Refused(Refusal::Unsupported),
        Fault::Refused(Refusal::Invalid),
        Fault::Cut,
        Fault::Inconsistent,
        Fault::TooLarge,
        Fault::Malformed,
    ];
    for op in [IdentityOp::AccountByLogin, IdentityOp::Standing] {
        for fault in faults {
            let world =
                World::new().with_account("octo-person", AccountKind::Person, Standing::Admin);
            let site = Faulty::new(FakeSite::new(&world)).on(Op::Identity(op), fault);
            let answer = ask(app(&site).as_mut(), "octo-person");
            assert_eq!(answer, Answer::Unread, "{op:?} {fault:?}");
            assert_eq!(
                enter("octo-person", "acme-web", &open(), &answer),
                Entry::Out(Why::Unread),
                "{op:?} {fault:?}"
            );
        }
    }
}

#[test]
fn text_that_is_no_login_is_never_sent_to_github() {
    for login in ["", "../octo", "octo[bot]", "octo person", "-octo", "octo\n"] {
        let world = World::new().with_account("octo", AccountKind::Person, Standing::Admin);
        let site = Faulty::new(FakeSite::new(&world));
        let answer = ask(app(&site).as_mut(), login);
        assert_eq!(answer, Answer::Unread, "{login:?}");
        assert_eq!(site.requests(), 0, "{login:?} was asked about");
    }
}

#[test]
fn a_login_that_only_looks_like_one_is_never_sent_to_github() {
    let world = World::new().with_account("octo-person", AccountKind::Person, Standing::Admin);
    for login in ["\u{43e}cto-person", "\u{ff4f}cto-person", "\u{212a}elvin"] {
        let site = Faulty::new(FakeSite::new(&world));
        let answer = ask(app(&site).as_mut(), login);
        assert_eq!(answer, Answer::Unread, "{login:?}");
        assert_eq!(site.requests(), 0, "{login:?} was asked about");
    }
}

#[test]
fn the_site_unchanged_lets_the_admin_in() {
    // The baseline the changed answers below are measured against.
    let answer = changed(|account| account, None);
    assert_eq!(
        enter("octo-person", "acme-web", &open(), &answer),
        Entry::In
    );
}

#[test]
fn an_account_of_another_realm_is_no_answer() {
    let answer = changed(
        |mut account| {
            account.realm = Realm::Tickets;
            account
        },
        None,
    );
    assert_eq!(answer, Answer::Unread);
    assert_eq!(
        enter("octo-person", "acme-web", &open(), &answer),
        Entry::Out(Why::Unread)
    );
}

#[test]
fn an_account_with_no_id_is_no_answer() {
    let answer = changed(
        |mut account| {
            account.id = None;
            account
        },
        None,
    );
    assert_eq!(answer, Answer::Unread);
}

#[test]
fn an_answer_for_another_account_is_reported_as_that_account_and_is_out() {
    let answer = changed(
        |mut account| {
            account.login = Login::new("someone-else");
            account
        },
        None,
    );
    assert_eq!(
        answer,
        Answer::Read {
            login: "someone-else".to_owned(),
            kind: AccountKind::Person,
            standing: Standing::Admin,
        }
    );
    assert_eq!(
        enter("octo-person", "acme-web", &open(), &answer),
        Entry::Out(Why::NotTheLogin)
    );
}

#[test]
fn an_account_gone_before_its_standing_is_read_has_no_account() {
    // Renamed or deleted between the two reads: GitHub has no account of
    // it now, which is not a failure to answer.
    let answer = changed(|account| account, Some(Outcome::NotFound));
    assert_eq!(answer, Answer::NoAccount);
    assert_eq!(
        enter("octo-person", "acme-web", &open(), &answer),
        Entry::Out(Why::NoAccount)
    );
}
