//! Two factories, web and port, each on a site of its own in memory.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use messages::{
    Agents, Body, DoneWhen, FactoryName, Id, Inbox, Kind, Login, OnDone, Policy, Press,
    PrivateLine, Put, Receiver, Request, RequestLimits, Rights, Seconds, Sender, Sides, State,
    TextSum, TicketRef, Visibility,
};
use messages_pass::{Clock, Factory, OnQueue, Queue, Report, Waits, World, once};
use messages_store::{Errand, Error, Fate, Notice, Placed, Pressed, Store, Writing};
use tehas_ports::fake::{FakeSite, Faulty, TicketSpec, World as Site};
use tehas_ports::{
    Account, AccountId, AccountKind, Actor, At, BoardAsk, Caller, CloseReason, Depth, Happened,
    Realm, Scope, Site as _, Standing, Ticket, TicketKey,
};
use testing::TestDir;

pub const US: Actor = Actor::Ours(Scope::Full);
pub const CALLER: Caller = Caller::new("test");
pub const NOW: Seconds = 1_800_000_000;
pub const PERSON: &str = "some-one";

/// The most that any policy opens.
pub const LOOSEST: Policy = Policy {
    agents: Agents::Alone,
    private: PrivateLine::AsWritten,
    done: OnDone::Release,
    limits: RequestLimits { open: 9, a_day: 9 },
};

/// What the queue says of a ticket that is free to start and waits.
pub const FREE: OnQueue = OnQueue {
    approved: Some(true),
    running: Some(false),
    in_review: Some(false),
};

type Queued = Arc<Mutex<HashMap<TicketKey, OnQueue>>>;

/// It knows what it was told of, and says None for all else.
struct Seen(Queued);

impl Queue for Seen {
    fn on(&self, ticket: &TicketKey) -> OnQueue {
        self.0
            .lock()
            .unwrap()
            .get(ticket)
            .copied()
            .unwrap_or_default()
    }
}

#[derive(Clone)]
pub struct Times {
    now: Arc<Mutex<Seconds>>,
    steady: Arc<Mutex<Duration>>,
}

impl Clock for Times {
    fn now(&self) -> Seconds {
        *self.now.lock().unwrap()
    }

    fn steady(&self) -> Duration {
        *self.steady.lock().unwrap()
    }
}

/// One side: its site, and what its queue says.
pub struct Side {
    pub world: Site,
    pub site: Arc<Faulty<FakeSite>>,
    pub queue: Queued,
}

impl Side {
    pub fn new(world: Site) -> Side {
        Side {
            site: Arc::new(Faulty::new(FakeSite::new(&world))),
            queue: Queued::default(),
            world,
        }
    }

    /// Its site answers as `faults` says from now on.
    pub fn faulty(&mut self, faults: impl FnOnce(Faulty<FakeSite>) -> Faulty<FakeSite>) {
        self.site = Arc::new(faults(Faulty::new(FakeSite::new(&self.world))));
    }

    /// What its queue says of ticket `n` from now on.
    pub fn queued(&self, n: u64, on: OnQueue) {
        self.queue.lock().unwrap().insert(self.world.key(n), on);
    }

    /// Closes ticket `n`.
    pub fn close(&self, n: u64, why: &CloseReason) {
        let site = FakeSite::new(&self.world);
        let mut tickets = site.ticket_writes(&US, CALLER).unwrap();
        tickets.close(&self.world.key(n), why).unwrap();
    }

    /// Its site gives no lasting id of ticket `n`.
    pub fn without_id(&self, n: u64) {
        let _ = self.world.clone().ticket(n, TicketSpec::no_stable);
    }

    /// Opens ticket `n` again. The site in memory cannot, so another item
    /// takes its number, and nothing tells the two apart: neither has an id.
    pub fn open_again(&self, n: u64) {
        let ticket = self.ticket(&self.world.key(n));
        let (was, events) = (ticket.digest, ticket.history.items);
        let comments = self.notes(n);
        assert_eq!(was.stable_id, None);
        let key = |n| self.world.key(n);
        let away = (1..).map(|k| 5_000 * k + n);
        let mut free = away.filter(|to| self.world.move_ticket(&key(n), key(*to)));
        let away = free.next().unwrap();
        let _ = self.world.clone().ticket(away, |t| t.text("moved"));
        let now = Some(self.world.now());
        let _ = self.world.clone().ticket(n, |t| {
            let again = t.title(&was.title).no_stable();
            let again = events.into_iter().fold(again, TicketSpec::seeded);
            let again = (comments.iter()).fold(again, |t, c| t.comment(&c.0, &c.1));
            again.event(Happened::Reopened, Some(PERSON), now)
        });
    }

    /// The comments on ticket `n`, the oldest first.
    pub fn comments(&self, n: u64) -> Vec<String> {
        self.notes(n).into_iter().map(|(_, body)| body).collect()
    }

    /// The same with the login of each one's author.
    fn notes(&self, n: u64) -> Vec<(String, String)> {
        let site = FakeSite::new(&self.world);
        let ask = BoardAsk::new(Depth::All);
        let mut board = site.board(&US, CALLER).unwrap();
        let item = board.work_item(&self.world.key(n), &ask).unwrap();
        let all = &item.ticket_comments().items;
        let login = |a: &Account| a.login.as_str().to_owned();
        all.iter()
            .map(|c| {
                (
                    c.author.as_ref().map_or_else(String::new, login),
                    c.body.clone(),
                )
            })
            .collect()
    }

    /// The ticket as anybody reads it now, past every fault.
    pub fn ticket(&self, key: &TicketKey) -> Ticket {
        let site = FakeSite::new(&self.world);
        let mut tickets = site.tickets(&US, CALLER).unwrap();
        tickets.ticket(key, tehas_ports::Depth::All, None).unwrap()
    }

    /// Everything that was filed here with a request's word, the oldest first.
    pub fn filed(&self) -> Vec<Ticket> {
        let site = FakeSite::new(&self.world);
        let mut tickets = site.tickets(&US, CALLER).unwrap();
        let bound = tehas_ports::Bound::new(1000).unwrap();
        let all = tickets.list(&Default::default(), bound).unwrap();
        let all = all.items().iter().map(|d| self.ticket(&d.key));
        all.filter(|t| t.text.starts_with("Request rq-")).collect()
    }

    pub fn account(&self, login: &str) -> AccountId {
        self.world.account(login, Realm::CodeHost).id.unwrap()
    }
}

/// The industry of a test.
pub struct Industry {
    dir: TestDir,
    pub web: Side,
    pub port: Side,
    pub times: Times,
    pub waits: Waits,
    pub policy: Policy,
    /// What port takes, and what web does.
    pub inbox: Option<Inbox>,
    pub web_takes: Option<Inbox>,
    /// The third factory of the settings, when there is one.
    pub kit: Option<Side>,
    /// web was taken out of the settings.
    pub web_gone: bool,
    pub blocked: Vec<(TicketRef, TicketRef)>,
}

impl Industry {
    /// Both are public, port lists web, and web has two tickets.
    pub fn new() -> Industry {
        Industry::of(|web| web, |port| port)
    }

    pub fn of(web: impl FnOnce(Site) -> Site, port: impl FnOnce(Site) -> Site) -> Industry {
        let site = |project: &str| {
            let site = Site::same_item().named(project);
            site.set_now(At::new(NOW));
            site.with_account(PERSON, AccountKind::Person, Standing::Write)
        };
        let web = web(site("acme/web"))
            .ticket(1, |t| t.title("A page needs a port"))
            .ticket(2, |t| t.title("Another page"));
        // The sites in memory all begin with one project id.
        let of_port = site("acme/port");
        of_port.made_again();
        of_port.made_again();
        let port = port(of_port).ticket(1, |t| t.title("Old work"));
        let web = Side::new(web);
        for n in [1, 2] {
            web.queued(n, FREE);
        }
        Industry {
            dir: TestDir::new("messages-pass"),
            web,
            port: Side::new(port),
            times: Times {
                now: Arc::new(Mutex::new(NOW)),
                steady: Arc::default(),
            },
            waits: Waits::default(),
            policy: LOOSEST,
            inbox: Some(Inbox {
                from: vec![FactoryName::new("web").unwrap()],
                kinds: vec![Kind::Note, Kind::Request],
                express: false,
            }),
            web_takes: None,
            kit: None,
            web_gone: false,
            blocked: vec![],
        }
    }

    pub fn path(&self) -> std::path::PathBuf {
        self.dir.join("messages.db")
    }

    pub fn store(&self) -> Store {
        Store::open(&self.path()).unwrap()
    }

    pub fn world(&self) -> World {
        let factory = |name: &str, side: &Side, inbox| Factory {
            name: FactoryName::new(name).unwrap(),
            project: side.world.project(),
            host: "code.example".into(),
            path: side.world.project().as_str().into(),
            site: side.site.clone(),
            inbox,
            queue: Arc::new(Seen(side.queue.clone())),
        };
        let mut factories = vec![factory("port", &self.port, self.inbox.clone())];
        if !self.web_gone {
            factories.push(factory("web", &self.web, self.web_takes.clone()));
        }
        if let Some(kit) = &self.kit {
            factories.push(factory("kit", kit, None));
        }
        World {
            factories,
            blocked: self.blocked.clone(),
        }
    }

    pub fn try_pass(&mut self) -> Result<Report, Error> {
        let (world, mut store) = (self.world(), self.store());
        let (policy, times) = (self.policy, self.times.clone());
        once(&world, &mut store, &policy, CALLER, &times, &mut self.waits)
    }

    pub fn pass(&mut self) -> Report {
        self.try_pass().unwrap()
    }

    /// Time goes on for all clocks.
    pub fn later(&self, secs: i64) {
        *self.times.now.lock().unwrap() += secs;
        *self.times.steady.lock().unwrap() += Duration::from_secs(secs.unsigned_abs());
        self.web.world.advance(secs);
        self.port.world.advance(secs);
    }

    /// Somebody sets the host's clock.
    pub fn set_host(&self, by: i64) {
        *self.times.now.lock().unwrap() += by;
    }

    /// The program ends and starts again.
    pub fn restart(&mut self) {
        self.waits = Waits::default();
    }

    /// The sides of `put` as the sites say now, past every fault. One that
    /// is not `known` could not be asked.
    fn sides(&self, put: &Put, known: [bool; 2]) -> Sides {
        let side = |of: Option<&FactoryName>, known: bool| {
            let of = match of.map(FactoryName::as_str) {
                Some("web") => Some(&self.web),
                Some("port") => Some(&self.port),
                _ => None,
            };
            let Some(of) = of.filter(|_| known) else {
                return messages::Side::UNKNOWN;
            };
            let mut host = FakeSite::new(&of.world).code_host(&US, CALLER).unwrap();
            messages::Side::read(&host.facts())
        };
        let to = match &put.to {
            Receiver::Factory(to) => Some(to),
            _ => None,
        };
        Sides {
            from: side(put.by.factory(), known[0]),
            to: side(to, known[1]),
        }
    }

    /// Puts it while only the sides that are `known` can be asked.
    pub fn try_put(&self, put: &Put, known: [bool; 2]) -> Placed {
        let (now, sides) = (self.times.now(), self.sides(put, known));
        let limits = &self.policy.limits;
        let mut store = self.store();
        // Its receiver takes all of the sender when it is put.
        let inbox = Inbox {
            from: put.by.factory().into_iter().cloned().collect(),
            kinds: vec![Kind::Note, Kind::Request],
            express: false,
        };
        let reach = messages::reaches(&messages::Sending {
            put,
            inbox: Some(&inbox),
            request: None,
            put_in: &sides,
            now: &sides,
            same_repository: false,
            chain: &[],
            press: None,
            sum: &TextSum::of("", ""),
        });
        store.put(put, &sides, &reach, limits, now).unwrap()
    }

    pub fn put(&self, put: &Put) -> Id {
        match self.try_put(put, [true; 2]) {
            Placed::New(id) => id,
            other => panic!("{other:?}"),
        }
    }

    pub fn fate(&self, of: Id) -> Fate {
        self.store().message(of).unwrap().unwrap().fate
    }

    pub fn requests(&self) -> Vec<Request> {
        self.store().requests().unwrap().read
    }

    pub fn writes(&self) -> Vec<Writing> {
        self.store().writes().unwrap().read
    }

    pub fn errands(&self) -> Vec<Errand> {
        self.writes().into_iter().map(|w| w.errand).collect()
    }

    /// Request `n` of web, filed as an issue of port. Gives its number.
    pub fn filed(&mut self, n: u64) -> u64 {
        let id = self.put(&request(n));
        self.pass();
        let all = self.requests();
        let of = all.iter().find(|r| r.id == id).expect("it is filed");
        let TicketKey::Number(no) = &of.issue else {
            panic!("{of:?}");
        };
        no.get()
    }

    pub fn state(&self) -> State {
        self.requests()[0].state.clone()
    }

    pub fn notices(&self) -> Vec<Notice> {
        let all = self.store().notices().unwrap().read;
        all.into_iter().map(|n| n.what).collect()
    }

    /// The text that `of` is filed as while its write waits.
    pub fn sum(&self, of: Id) -> TextSum {
        let put = self.store().message(of).unwrap().unwrap().put;
        let all = self.writes().into_iter();
        let mut own = all.filter(|w| w.message == of && w.errand == Errand::Issue);
        let token = own.next().unwrap().token;
        let asking = put.about.as_ref().unwrap().ticket.clone();
        let link = self.web.ticket(&asking).digest.link;
        let world = self.world();
        let side = |side: &Side| {
            let mut host = side.site.inner().code_host(&US, CALLER).unwrap();
            Some(if host.facts().unwrap().public {
                Visibility::Public
            } else {
                Visibility::Private
            })
        };
        let port = &world.factories[0];
        let way = messages::Way {
            from: side(&self.web),
            to: side(&self.port),
            asking: Some(&link),
            home: ticket_text::Home {
                repo: port.project.as_str(),
                host: &port.host,
                path: &port.path,
            },
            private: &[],
        };
        messages::request_text(&put, token, &way).unwrap().sum()
    }

    /// Somebody with every right presses for the text as it is now, and is
    /// shown a private side and a public one. Gives the sum of the text.
    pub fn press(&self, of: Id, account: AccountId) -> TextSum {
        let put = self.store().message(of).unwrap().unwrap().put;
        let mut shown = self.sides(&put, [true; 2]);
        shown.from.seen = Some(Visibility::Private);
        shown.to.seen = Some(Visibility::Public);
        let press = Pressed {
            press: Press {
                by: Login::new(PERSON).unwrap(),
                at: self.times.now(),
                sum: self.sum(of),
                rights: Rights {
                    approves_asking: Some(true),
                    approves_asked: Some(true),
                    reads_asked: Some(true),
                },
                from: shown.from,
                to: shown.to,
            },
            account,
        };
        let mut store = self.store();
        store.press(of, &press.press, &press.account).unwrap();
        press.press.sum
    }

    pub fn person(&self) -> AccountId {
        self.web.account(PERSON)
    }
}

pub fn ticket(factory: &str, key: TicketKey) -> TicketRef {
    TicketRef {
        factory: FactoryName::new(factory).unwrap(),
        ticket: key,
    }
}

/// web's millwright asks port for a change, for web's ticket `n`.
pub fn request(n: u64) -> Put {
    let key = TicketKey::Number(n.try_into().unwrap());
    Put {
        by: Sender::Millwright(FactoryName::new("web").unwrap()),
        to: Receiver::Factory(FactoryName::new("port").unwrap()),
        about: Some(ticket("web", key)),
        key: None,
        body: Body::Request {
            text: "Add a flag for the port\n\nThe page needs it.".into(),
            done: DoneWhen::Merged,
            express: false,
        },
    }
}

pub fn saying(put: Put, words: &str) -> Put {
    Put {
        body: Body::Request {
            text: words.into(),
            done: DoneWhen::Merged,
            express: false,
        },
        ..put
    }
}

/// How many tickets there are in [`another`] repository.
pub const STRANGERS: u64 = 24;

/// A repository of others, with tickets under the same numbers and ids of its
/// own.
pub fn another(name: &str) -> Site {
    let site = Site::same_item().named(name);
    site.set_now(At::new(NOW));
    site.made_again();
    let site = site.with_account(PERSON, AccountKind::Person, Standing::Write);
    // So that no id here is one of the first repository's.
    let site = (5_000..5_040).fold(site, |site, n| site.ticket(n, |t| t));
    (1..=STRANGERS).fold(site, |site, n| {
        site.ticket(n, |t| t.author("stranger").title("Of others"))
    })
}
