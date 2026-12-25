//! The made-up adapter host this tree's workshop reaches in the hop from
//! 2.1: the code host behind the sockets of its rows, where 2.1's programs
//! ask the made-up GitHub ([`super::fake_github`]). It holds the same issue
//! and signs in the same person.

use std::sync::Arc;

use port_site::testing::Hosts;
use tehas_adapter_api::credential::{Args, CredentialHost, Method, end_mint, end_signed_in};
use tehas_adapter_api::frame::Item;
use tehas_adapter_api::lend::Desk;
use tehas_adapter_api::sockets::Socket;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AccountKind, Act, Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost,
    CodeHostWrites, GitRemote, Got, Identity, Mark, Marker, MeterRow, Minted, Named, Outcome,
    ProjectName, Realm, Refusal, Runs, Scope, Secret, SignedIn, Site, SitePage, Standing,
    TicketWrites, Tickets, Token, Unread, WebLink,
};

use super::fake_github::{LOGIN, TOKEN, USER_TOKEN};

/// When a token this host gives ends: far past any run.
const ENDS: i64 = 4_000_000_000;

/// The adapter host of a host whose one factory is of `repo`, `private` or
/// public, with `issue` there, ready to start, titled `title`.
pub(super) fn start(repo: &str, private: bool, issue: u64, title: &str) -> Hosts {
    let world = World::new()
        .named(repo)
        .with_account(LOGIN, AccountKind::Person, Standing::Write)
        .ticket(issue, |t| t.title(title).author(LOGIN));
    let world = if private { world.private() } else { world };
    FakeSite::new(&world)
        .ticket_writes(&Actor::Ours(Scope::Full), Caller::new("industry-hop"))
        .expect("the made-up host writes its own ticket")
        .mark(&world.key(issue), &Mark::Act(Act::Approve))
        .expect("the made-up ticket is ready");
    let report = World::new().named(workshop::report::REPO);
    let row = |w: &World| -> Arc<dyn Site> { Arc::new(OnePerson::new(w)) };
    Hosts::with_credential(
        &[(repo, row(&world)), (workshop::report::REPO, row(&report))],
        Arc::new(Keys(world)),
    )
}

/// What the rows answer the credential port with.
struct Keys(World);

impl CredentialHost for Keys {
    fn credential(
        &self,
        _socket: Socket,
        method: Method,
        args: &Args,
        _for_project: Option<&str>,
        _at: Option<At>,
        _desk: &Desk,
    ) -> Result<Item, Outcome> {
        match method {
            Method::Mint => {
                let scope = args.scope.ok_or(Outcome::Refused(Refusal::Invalid))?;
                end_mint(&Minted::new(
                    Token::new(Secret::new(TOKEN), At::new(ENDS)),
                    scope,
                    self.0.project(),
                    self.0.project_id(),
                ))
                .ok_or(Outcome::Unread(Unread::Malformed))
            }
            Method::SignedIn if args.code.as_ref().is_some_and(|c| c.expose() == "good") => {
                Ok(end_signed_in(&SignedIn::new(
                    self.0.account(LOGIN, Realm::CodeHost),
                    Token::new(Secret::new(USER_TOKEN), At::new(ENDS)),
                )))
            }
            Method::SignedIn => Err(Outcome::Forbidden),
            _ => Err(Outcome::Refused(Refusal::Unsupported)),
        }
    }
}

/// The made-up site of a world, where every session's key is the one
/// person's: the workshop makes a key at the sign-in, and the world learns
/// it when a handle is first opened with it.
struct OnePerson {
    world: World,
    site: Arc<dyn Site>,
}

impl OnePerson {
    fn new(world: &World) -> OnePerson {
        OnePerson {
            world: world.clone(),
            site: Arc::new(FakeSite::new(world)),
        }
    }

    fn by(&self, by: &Actor) -> &dyn Site {
        if let Actor::Person(key) = by
            && self.world.person_account(key, Realm::CodeHost).is_none()
        {
            self.world.clone().person(key.as_str(), LOGIN);
        }
        self.site.as_ref()
    }
}

impl Site for OnePerson {
    fn realms(&self) -> &[Realm] {
        self.site.realms()
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.by(by).tickets(by, caller)
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.by(by).ticket_writes(by, caller)
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.by(by).blueprints(by, caller)
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.by(by).blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.by(by).code_host(by, caller)
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.by(by).code_host_writes(by, caller)
    }
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.by(by).identity(by, caller)
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.by(by).board(by, caller)
    }
    fn runs(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Runs + Send>> {
        self.by(by).runs(by, caller)
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.site.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.site.mark_name(mark)
    }
    fn marker_text(&self, marker: &Marker) -> String {
        self.site.marker_text(marker)
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.site.read_names(text)
    }
    fn project_of(&self, remote: &GitRemote) -> Option<ProjectName> {
        self.site.project_of(remote)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.site.read_page(page)
    }
    fn holds_marker(&self, text: &str) -> bool {
        self.site.holds_marker(text)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(OnePerson {
            world: self.world.clone(),
            site: self.site.until(until),
        })
    }
}
