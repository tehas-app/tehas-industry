//! A request's whole life, from the moment it is put until it is over or a
//! person was told, and open again. People, sites, queues and programs do
//! what they like in any order. [`Life::look`] holds what must be so after
//! each pass, and [`Life::ends`] what must be so in the end.
//!
//! What it leaves out: a write that lands after the program that sent it is
//! gone, which the site in memory cannot do. The model of the crate messages
//! has that (tests/it/filing.rs).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;

use messages::{Id, Policy, Request, State, TextSum, Token};
use messages_pass::{OnQueue, Waits, once};
use messages_store::{Fate, Notice, Placed, Store};
use rusqlite::Connection;
use tehas_ports::fake::{CodeHostOp, Fault, IdentityOp, Op, TicketsOp, World as Site};
use tehas_ports::{Act, At, CloseReason, Closer, Pool, Site as _, TicketKey, TicketState};

use crate::support::{
    CALLER, FREE, Industry, LOOSEST, PERSON, STRANGERS, Side, US, another, request, saying,
};

const DAY: i64 = 24 * 60 * 60;
/// The most calls that one pass may make.
const BOUND: u32 = 200;
/// How many lives, and how many things happen in each.
const LIVES: u64 = 160;
const STEPS: u64 = 26;
/// web's tickets.
const TICKETS: u64 = 4;

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[usize::try_from(self.below(all.len() as u64)).unwrap()]
    }
}

/// One repository for good: whether it was made for web, and whether it was
/// behind that name first.
type Repo = (bool, bool);

/// One ticket for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Spot {
    repo: Repo,
    no: u64,
}

/// What was true when a request was put.
struct Asked {
    /// The sender could see which repository the ticket is in.
    known: bool,
    /// Everybody could read its words, and the sender knew that.
    public: bool,
    /// Where it was to go, if the sender could see that.
    to: Option<Repo>,
}

struct Life {
    all: Industry,
    dice: Dice,
    /// Its sites give lasting ids. Without them a ticket can be opened again
    /// here, and only its project tells it from another one.
    ids: bool,
    /// The repository that is not behind the name now, of web and of port.
    away: [Site; 2],
    /// Which one is behind the name of web and of port, and which is not.
    behind: [Repo; 2],
    away_is: [Repo; 2],
    /// The private repositories.
    hidden: HashSet<Repo>,
    /// What the other program knows. Both use one file.
    other: Waits,
    asked: HashMap<Id, Asked>,
    /// The texts that a person said yes to, and for which repository.
    presses: Vec<(Id, TextSum, Repo)>,
    /// Which ticket asked, as it was at the put. Where that was not known, it
    /// is the one that the last press was for.
    askers: HashMap<Id, Spot>,
    /// The requests whose ticket was read since.
    read: HashSet<Id>,
    /// The repository each request's issue is in.
    issues: HashMap<Id, Spot>,
    /// The requests whose ticket a person released since it asked.
    freed: HashSet<Id>,
    /// The requests whose ticket was closed or gone in some pass. That ends a
    /// request for good, also when the ticket is there again.
    unneeded: HashSet<Id>,
    /// port's issues that a change closed.
    merged: HashSet<Spot>,
    /// port's issues as they were when they were last behind its name.
    states: HashMap<Spot, TicketState>,
    /// The comments that were seen, by their word, and where.
    seen: HashMap<String, Spot>,
    said: Vec<(Id, String)>,
    /// The requests whose issue was seen.
    issue_seen: HashSet<Id>,
    changes: u64,
    log: Vec<String>,
}

impl Life {
    fn new(seed: u64) -> Life {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let ids = dice.one_in(2);
        let private = [0; 4].map(|_| dice.one_in(3));
        let side = |site: Site, private: bool| {
            let site = (3..=TICKETS).fold(site, |site, n| site.ticket(n, |t| t.title("A page")));
            let site = if private { site.private() } else { site };
            (1..=TICKETS).fold(site, |site, n| {
                site.ticket(n, |t| if ids { t } else { t.no_stable() })
            })
        };
        let mut all = Industry::of(|web| side(web, private[0]), |port| side(port, private[1]));
        all.policy = if dice.one_in(4) {
            Policy::OWNER_ANSWERS
        } else {
            LOOSEST
        };
        all.policy.limits = LOOSEST.limits;
        let away = [("acme/web", "acme/pages"), ("acme/port", "acme/pier")];
        let mut strangers = private[2..].iter();
        let away = away.map(|(same, new)| {
            let site = another(if dice.one_in(2) { same } else { new });
            if same == "acme/port" {
                site.made_again();
                site.made_again();
            }
            let site = if *strangers.next().unwrap() {
                site.private()
            } else {
                site
            };
            let without = |site: Site, n| site.ticket(n, |t| t.no_stable());
            if ids {
                site
            } else {
                (1..=STRANGERS).fold(site, without)
            }
        });
        let (behind, away_is) = (
            [(true, true), (false, true)],
            [(true, false), (false, false)],
        );
        let every = behind.into_iter().chain(away_is).zip(private);
        Life {
            hidden: every.filter(|(_, is)| *is).map(|(of, _)| of).collect(),
            all,
            dice,
            ids,
            away,
            behind,
            away_is,
            other: Waits::default(),
            asked: HashMap::new(),
            presses: Vec::new(),
            askers: HashMap::new(),
            read: HashSet::new(),
            issues: HashMap::new(),
            freed: HashSet::new(),
            unneeded: HashSet::new(),
            merged: HashSet::new(),
            states: HashMap::new(),
            seen: HashMap::new(),
            said: Vec::new(),
            issue_seen: HashSet::new(),
            changes: 100,
            log: vec![format!("ids {ids}, private {private:?}")],
        }
    }

    fn side(&self, web: bool) -> &Side {
        if web { &self.all.web } else { &self.all.port }
    }

    fn here(&self, web: bool, no: u64) -> Spot {
        let repo = self.behind[usize::from(!web)];
        Spot { repo, no }
    }

    /// The factory that works on this repository now.
    fn at(&self, repo: Repo) -> Option<&Side> {
        let web = self.behind.iter().position(|is| *is == repo)? == 0;
        Some(self.side(web))
    }

    /// The ticket's state, if it is still behind its name and number.
    fn state(&self, of: Spot) -> Option<TicketState> {
        let side = self.at(of.repo)?;
        let key = side.world.key(of.no);
        let site = tehas_ports::fake::FakeSite::new(&side.world);
        let mut tickets = site.tickets(&US, CALLER).unwrap();
        let got = tickets.several(&[key]).pop().unwrap().1;
        got.ok().map(|t| t.state)
    }

    /// The same, for a ticket of web's or one of port's: a factory sees none
    /// that is behind the other one's name.
    fn seen_by(&self, web: bool, of: Spot) -> Option<TicketState> {
        let own = self.behind[usize::from(!web)] == of.repo;
        self.state(of).filter(|_| own)
    }

    fn later(&mut self, secs: i64) {
        self.all.later(secs);
        for away in &self.away {
            away.advance(secs);
        }
    }

    /// Something happens.
    fn step(&mut self) {
        let secs = self.dice.of(&[1, 120, 120, 120, 1_200, 7_200, DAY]);
        self.later(secs);
        let web = 1 + self.dice.below(TICKETS);
        let issues = self.all.requests();
        let issue = (!issues.is_empty()).then(|| {
            let at = self.dice.below(issues.len() as u64);
            number(&issues[usize::try_from(at).unwrap()].issue)
        });
        let what = self.dice.below(27);
        self.log.push(format!("+{secs}s {what} on {web} {issue:?}"));
        match (what, issue) {
            (0..=5, _) => self.put(web),
            (6, _) => self.release(web),
            (7, _) => self.press(),
            (8, _) => {
                let why = self.dice.of(&[0, 1]);
                self.close(true, web, why);
            }
            (9, _) => self.open_again(true, web),
            (10, _) => self.elsewhere(),
            (11, _) => self.hide(),
            (12, _) => {
                self.all.inbox = match self.all.inbox.take() {
                    Some(_) => None,
                    None => Industry::new().inbox,
                };
            }
            (13, _) => {
                let on = self.queue();
                self.all.web.queued(web, on);
            }
            (14, _) => self.gone(true, web),
            (15..=16, Some(n)) => {
                let on = self.queue();
                self.all.port.queued(n, on);
            }
            (17, Some(n)) => self.gone(false, n),
            (18..=19, Some(n)) => self.open_again(false, n),
            (20..=21, Some(n)) => self.merge(n),
            (22..=24, Some(n)) => {
                let why = self.dice.below(3);
                self.close(false, n, why);
            }
            (25, _) => self.trade(),
            _ => {}
        }
    }

    fn put(&mut self, web: u64) {
        let secret = format!("use ghp_{}", "a1B2".repeat(9));
        let long = "word ".repeat(12_100);
        let plain = "Add a flag for the port";
        let names = "as in https://code.example/acme/web/pull/3";
        let words = [plain, plain, plain, plain, names, &secret];
        let words = if self.dice.one_in(40) {
            &long
        } else {
            self.dice.of(&words)
        };
        let put = saying(request(web), words);
        let known = [!self.dice.one_in(6), !self.dice.one_in(6)];
        if let Placed::New(id) = self.all.try_put(&put, known) {
            let [from, to] = self.behind;
            let asked = Asked {
                known: known[0],
                public: known[0] && !self.hidden.contains(&from),
                to: known[1].then_some(to),
            };
            self.log.push(format!("{id:?} known {known:?}"));
            self.asked.insert(id, asked);
            if known[0] {
                self.askers.insert(id, self.here(true, web));
            }
        }
        // Before anybody read it.
        match self.dice.below(12) {
            0 => self.elsewhere(),
            1 => self.trade(),
            _ => {}
        }
    }

    fn now(&self) -> i64 {
        messages_pass::Clock::now(&self.all.times)
    }

    fn release(&mut self, web: u64) {
        let at = self.here(true, web);
        if self.state(at).is_none() {
            return;
        }
        let ready = |t: tehas_ports::fake::TicketSpec| t.act(Act::Approve, PERSON);
        let _ = self.all.web.world.clone().ticket(web, ready);
        let waits = self.askers.iter();
        let waits = waits.filter(|(id, asker)| **asker == at && self.read.contains(id));
        self.freed.extend(waits.map(|(id, _)| *id));
    }

    /// Somebody presses for the oldest draft that waits for it.
    fn press(&mut self) {
        let all = self.all.store().undecided().unwrap().read;
        // One that could not be sent for a day is over, and was told.
        let writes = self.all.writes();
        let goes = |id: Id| writes.iter().any(|w| w.message == id);
        let mut drafts = all.iter().filter(|m| matches!(m.fate, Fate::Asks(_)));
        let draft = drafts.find(|m| goes(m.id));
        if let Some(draft) = draft
            && let Some(asking) = &draft.put.about
            && let at = self.here(true, number(&asking.ticket))
            && self.state(at).is_some()
        {
            let sum = self.all.press(draft.id, self.all.person());
            self.presses.push((draft.id, sum, self.behind[1]));
            if !self.asked[&draft.id].known {
                self.askers.insert(draft.id, at);
            }
        }
    }

    fn close(&mut self, web: bool, no: u64, why: u64) {
        let mut why = [CloseReason::Done, CloseReason::NotPlanned]
            .get(usize::try_from(why).unwrap())
            .cloned();
        if why.is_none() {
            let other = self.all.port.world.key(1);
            why = Some(CloseReason::Duplicate(other));
        }
        if self.state(self.here(web, no)) == Some(TicketState::Open) {
            self.side(web).close(no, &why.unwrap());
        }
    }

    /// The change that closes port's issue merges.
    fn merge(&mut self, no: u64) {
        let at = self.here(false, no);
        if self.state(at) != Some(TicketState::Open) {
            return;
        }
        self.changes += 1;
        let (change, head) = (self.changes, format!("work-{}", self.changes));
        let world = self.all.port.world.clone();
        let world = world.change(change, &head, |c| c.closes(no));
        world.merge_change(change, PERSON);
        let by = Closer::Change {
            no: std::num::NonZeroU64::new(change).unwrap().into(),
            merged: true,
        };
        if self.state(at) == Some(TicketState::Open) {
            let _ = world.ticket(no, |t| t.closed_by(CloseReason::Done, by));
        }
        self.merged.insert(at);
    }

    fn open_again(&mut self, web: bool, no: u64) {
        let at = self.here(web, no);
        let closed = matches!(self.state(at), Some(TicketState::Closed(_)));
        if closed && !self.ids {
            self.side(web).open_again(no);
            self.merged.remove(&at);
        }
    }

    /// The ticket is deleted, or moved where nobody follows it.
    fn gone(&mut self, web: bool, no: u64) {
        if self.dice.one_in(3) {
            let world = &self.side(web).world;
            world.move_ticket(&world.key(no), world.key(90_000 + no));
        }
    }

    /// The factory is pointed at another repository, or back.
    fn elsewhere(&mut self) {
        let side = usize::from(self.dice.one_in(2));
        let own = [&mut self.all.web, &mut self.all.port];
        let [web, port] = own;
        let own = if side == 0 { web } else { port };
        std::mem::swap(&mut own.world, &mut self.away[side]);
        std::mem::swap(&mut self.behind[side], &mut self.away_is[side]);
        self.log.push(format!("behind {:?}", self.behind));
    }

    /// The two factories change places.
    fn trade(&mut self) {
        std::mem::swap(&mut self.all.web.world, &mut self.all.port.world);
        self.behind.swap(0, 1);
        self.log.push(format!("behind {:?}", self.behind));
    }

    fn hide(&mut self) {
        let web = self.dice.one_in(2);
        let _ = self.side(web).world.clone().private();
        self.hidden.insert(self.behind[usize::from(!web)]);
    }

    fn queue(&mut self) -> OnQueue {
        let read = |dice: &mut Dice| dice.of(&[None, Some(false), Some(true)]);
        if self.dice.one_in(2) {
            return self.dice.of(&[FREE, OnQueue::default()]);
        }
        OnQueue {
            approved: read(&mut self.dice),
            running: read(&mut self.dice),
            in_review: read(&mut self.dice),
        }
    }

    /// The sites answer as they like in the next pass.
    fn trouble(&mut self, some: bool) {
        let until = At::new(self.now() + 600);
        let ops = [
            Op::Tickets(TicketsOp::File),
            Op::Tickets(TicketsOp::File),
            Op::Tickets(TicketsOp::Note),
            Op::Tickets(TicketsOp::Note),
            Op::Tickets(TicketsOp::Several),
            Op::Tickets(TicketsOp::SeveralWithClosers),
            Op::Tickets(TicketsOp::History),
            Op::Tickets(TicketsOp::FiledBy),
            Op::Tickets(TicketsOp::Recent),
            Op::CodeHost(CodeHostOp::Facts),
            Op::Identity(IdentityOp::Me),
        ];
        let faults = [
            Fault::Timeout,
            Fault::TimeoutMaybe { applied: true },
            Fault::TimeoutMaybe { applied: false },
            Fault::Server { applied: true },
            Fault::Forbidden,
            Fault::Cut,
            Fault::Spent {
                pool: Pool::Calls,
                until,
            },
        ];
        for web in [true, false] {
            let armed = (some && self.dice.one_in(3)).then(|| {
                let times = 1 + u32::try_from(self.dice.below(2)).unwrap();
                (self.dice.of(&ops), self.dice.of(&faults), times)
            });
            if let Some(armed) = armed {
                self.log.push(format!("web {web}: {armed:?}"));
            }
            let side = if web {
                &mut self.all.web
            } else {
                &mut self.all.port
            };
            side.faulty(|f| match armed {
                Some((op, fault, times)) => f.on(op, fault).times(times),
                None => f,
            });
        }
    }

    /// It is the other program's turn.
    fn swap(&mut self) {
        std::mem::swap(&mut self.all.waits, &mut self.other);
    }

    /// One of the two programs makes its pass. It may be killed in it, and
    /// the other one may come in the middle.
    fn pass(&mut self, some: bool) {
        self.trouble(some);
        if some && self.dice.one_in(6) {
            self.two_at_once();
        }
        let killed = some && self.dice.one_in(8);
        let db = Connection::open(self.all.path()).unwrap();
        if killed {
            db.execute_batch(
                "CREATE TRIGGER killed BEFORE UPDATE ON message_writes
                 WHEN OLD.account IS NOT NULL
                 BEGIN SELECT RAISE(ABORT, 'killed'); END;",
            )
            .unwrap();
        }
        let got = self.all.try_pass();
        if killed {
            db.execute_batch("DROP TRIGGER killed").unwrap();
        }
        self.log.push(format!("pass, killed {killed}: {got:?}"));
        match got {
            Ok(report) => assert_eq!(report.unread, []),
            Err(why) => {
                assert!(killed, "{why:?}");
                self.all.restart();
            }
        }
        self.look(&db);
    }

    /// Right before a write goes, the other program makes its pass.
    fn two_at_once(&mut self) {
        let world = self.all.world();
        let (path, times, policy) = (self.all.path(), self.all.times.clone(), self.all.policy);
        let waits = Mutex::new(std::mem::take(&mut self.other));
        self.all.web.faulty(|f| {
            f.when(Op::Tickets(TicketsOp::Note), 1, move |_| {
                let mut store = Store::open(&path).unwrap();
                let mut waits = waits.lock().unwrap();
                once(&world, &mut store, &policy, CALLER, &times, &mut waits).unwrap();
            })
        });
    }

    /// What must hold after every pass. Nothing happened since it began, so
    /// the tickets are now as they were when it wrote.
    fn look(&mut self, db: &Connection) {
        self.keep();
        let calls = self.all.web.site.requests() + self.all.port.site.requests();
        assert!(calls <= BOUND, "{calls} calls in one pass");
        let tokens = tokens(db);
        self.one_issue_each(&tokens);
        let numbers: HashSet<u64> = (1..=TICKETS)
            .chain(self.issues.values().map(|issue| issue.no))
            .collect();
        for web in [true, false] {
            for no in &numbers {
                let at = self.here(web, *no);
                if self.state(at).is_some() {
                    for comment in self.side(web).comments(*no) {
                        self.comment(at, &comment, &tokens);
                    }
                }
            }
        }
    }

    /// Notes which issue was filed, the first time that this is kept, and
    /// whose ticket was read.
    fn keep(&mut self) {
        for (id, at) in &self.askers {
            if self.seen_by(true, *at) != Some(TicketState::Open) {
                self.unneeded.insert(*id);
            }
        }
        for r in self.all.requests() {
            let issue = self.here(false, number(&r.issue));
            let repo = self.issues.get(&r.id).map_or(issue.repo, |was| was.repo);
            let at = Spot { repo, ..issue };
            self.issues.insert(r.id, at);
            if let Some(state) = self.seen_by(false, at) {
                self.states.insert(at, state);
            }
        }
        let store = self.all.store();
        for id in (1..).map(Id) {
            let Some(m) = store.message(id).unwrap() else {
                break;
            };
            if m.asker.is_some() {
                self.read.insert(id);
            }
        }
    }

    /// At most one issue of a request, and none names a private repository
    /// where others read it.
    fn one_issue_each(&mut self, tokens: &HashMap<String, Id>) {
        let mut filed: BTreeMap<Id, u32> = BTreeMap::new();
        let [web, port] = [&self.all.web, &self.all.port].map(|side| side.world.clone());
        let worlds = [web, port].into_iter().chain(self.away.clone());
        let repos = self.behind.into_iter().chain(self.away_is);
        for (world, repo) in worlds.zip(repos).collect::<Vec<_>>() {
            for ticket in Side::new(world.clone()).filed() {
                let of = tokens.get(word(&ticket.text)).expect("a word of ours");
                if !self.ids && ticket.digest.stable_id.is_some() {
                    let _ = (world.clone()).ticket(number(&ticket.digest.key), |t| t.no_stable());
                }
                *filed.entry(*of).or_default() += 1;
                if self.issue_seen.insert(*of) {
                    let no = number(&ticket.digest.key);
                    let sum = TextSum::of(&ticket.digest.title, &ticket.text);
                    self.may_stand_there(*of, repo, &sum);
                    self.names_nothing_private(Spot { repo, no }, &ticket.text);
                }
            }
        }
        assert!(filed.values().all(|n| *n == 1), "two issues: {filed:?}");
        for (id, _) in filed {
            assert!(
                !matches!(self.all.fate(id), Fate::Refused(_) | Fate::Dropped),
                "{id:?} was refused, and its issue is there"
            );
        }
    }

    /// An issue is new in `repo`: a person pressed for this very text and
    /// repository, unless everybody could read the words from the first and it
    /// went where it was to go. The ticket that asked is behind its name.
    fn may_stand_there(&self, of: Id, repo: Repo, sum: &TextSum) {
        assert_eq!(repo, self.behind[1], "filed elsewhere");
        let from = self.behind[0];
        let mut own = self.presses.iter().filter(|(id, ..)| *id == of);
        let pressed = own.any(|(_, text, to)| text == sum && *to == repo);
        let asked = &self.asked[&of];
        let words = asked.public && !self.hidden.contains(&from);
        let open = !self.hidden.contains(&repo);
        assert!(
            pressed || words || !open,
            "{of:?}: private words are public, and nobody pressed"
        );
        assert!(
            pressed || asked.to == Some(repo),
            "{of:?} went to another repository, and nobody pressed"
        );
        let asker = self.askers.get(&of).map(|at| at.repo);
        assert_eq!(asker, Some(from), "{of:?} was asked for by nobody here");
    }

    fn comment(&mut self, at: Spot, text: &str, tokens: &HashMap<String, Id>) {
        let word = word(text);
        let Some(of) = tokens.get(word).copied() else {
            assert!(!text.contains("rq-"), "{text}");
            return;
        };
        if let Some(before) = self.seen.insert(word.to_owned(), at) {
            assert_eq!(before, at, "said twice: {text}");
            let all = self.at(at.repo).unwrap().comments(at.no);
            let same = all.iter().filter(|c| c.contains(word)).count();
            assert_eq!(same, 1, "said twice: {text}");
            return;
        }
        self.said.push((of, text.to_owned()));
        // New: it is to be true now.
        let requests = self.all.requests();
        let r = requests.iter().find(|r| r.id == of);
        let on = if text.contains("No longer needed") {
            self.issues.get(&of)
        } else {
            self.askers.get(&of)
        };
        assert_eq!(on, Some(&at), "on another ticket: {text}");
        let said = self.is_true(of, r, text);
        assert!(said, "not true now: {text}\n{r:?}");
        self.names_nothing_private(at, text);
    }

    /// Others who read `text` where it stands learn of no repository that
    /// they cannot read.
    fn names_nothing_private(&self, at: Spot, text: &str) {
        let own = self.at(at.repo).unwrap().world.project();
        for repo in self.behind {
            let name = self.at(repo).unwrap().world.project();
            let hidden = !self.hidden.contains(&at.repo) && self.hidden.contains(&repo);
            let told = hidden && name != own && text.contains(name.as_str());
            assert!(!told, "names {name:?}: {text}");
        }
    }

    /// Whether `text` is true of the tickets as they are.
    fn is_true(&self, of: Id, r: Option<&Request>, text: &str) -> bool {
        let asking = self.askers.get(&of).and_then(|at| self.seen_by(true, *at));
        let issue = self.issues.get(&of).copied();
        // What became of an issue stays true when its repository is not
        // behind the name any more, or it was moved away.
        let state = issue.and_then(|at| self.states.get(&at)).cloned();
        let merged = issue.is_some_and(|at| self.merged.contains(&at));
        let done = matches!(state, Some(TicketState::Closed(CloseReason::Done)));
        if text.contains("was not filed") {
            r.is_none() && matches!(self.all.fate(of), Fate::Refused(_) | Fate::Dropped)
        } else if text.contains("Held by") {
            asking == Some(TicketState::Open)
                && !self.freed.contains(&of)
                && r.is_some_and(|r| !r.state.ended())
        } else if text.contains("is merged") {
            done && merged
        } else if text.contains("said no") {
            state == Some(TicketState::Closed(CloseReason::NotPlanned))
        } else if text.contains("ended without a change") {
            matches!(state, Some(TicketState::Closed(_))) && !merged
        } else if text.contains("is open again") {
            issue.and_then(|at| self.seen_by(false, at)) == Some(TicketState::Open)
        } else if text.contains("takes no requests") {
            issue.is_some_and(|at| self.behind[1] != at.repo)
        } else if text.contains("No longer needed") {
            self.unneeded.contains(&of)
        } else {
            text.contains("goes on in another issue") && r.is_some_and(|r| r.followed)
        }
    }

    /// With nothing but drafts that wait for a person, and nothing new, a
    /// pass asks no site anything.
    fn drafts_cost_nothing(&mut self) {
        for _ in 0..4 {
            self.pass(false);
        }
        let drafts = self.all.store().undecided().unwrap().read;
        let asks = drafts.iter().all(|m| matches!(m.fate, Fate::Asks(_)));
        let only = self.all.writes().len() == drafts.len() && self.all.requests().is_empty();
        if asks && only {
            let calls = self.all.web.site.requests() + self.all.port.site.requests();
            assert_eq!(calls, 0, "for {} drafts", drafts.len());
        }
    }

    /// Nobody does anything any more, and the sites answer. After sixteen
    /// days each request is over and that was told, or a person was.
    fn ends(&mut self) {
        self.log.push("the end".to_owned());
        for _ in 0..3 {
            self.later(120);
            self.pass(false);
        }
        for _ in 0..17 {
            self.later(DAY);
            self.swap();
            self.pass(false);
        }
        for _ in 0..3 {
            self.later(1_200);
            self.pass(false);
        }
        let store = self.all.store();
        let notices = store.notices().unwrap().read;
        let told = |of: Id, what: fn(&Notice) -> bool| {
            notices.iter().any(|n| n.message == of && what(&n.what))
        };
        let stopped = |n: &Notice| matches!(n, Notice::Stopped(..));
        let requests = self.all.requests();
        for id in (1..).map(Id) {
            let Some(m) = store.message(id).unwrap() else {
                break;
            };
            let said = |words: &str| {
                self.said
                    .iter()
                    .any(|(of, t)| *of == id && t.contains(words))
            };
            let known = match (&m.fate, requests.iter().find(|r| r.id == id)) {
                (Fate::Refused(_) | Fate::Dropped, _) => {
                    let no_ticket = |n: &Notice| format!("{n:?}") == "NoTicket";
                    said("was not filed") || told(id, stopped) || told(id, no_ticket)
                }
                (Fate::Asks(_), _) => told(id, |n| format!("{n:?}").starts_with("Press")),
                (_, None) => told(id, stopped),
                (_, Some(r)) => {
                    let words = match r.state {
                        State::Done(_) => "is merged",
                        State::Declined => "said no",
                        State::Answered { .. } => "ended without a change",
                        State::Withdrawn => "No longer needed",
                        _ => "",
                    };
                    let quiet = |n: &Notice| matches!(n, Notice::Quiet | Notice::Unclear(_));
                    if words.is_empty() {
                        told(id, quiet)
                    } else {
                        said(words) || told(id, stopped)
                    }
                }
            };
            assert!(known, "nobody was told: {m:?} {notices:?}");
        }
    }
}

fn number(key: &TicketKey) -> u64 {
    match key {
        TicketKey::Number(n) => n.get(),
        TicketKey::Key(_) => panic!("{key:?}"),
    }
}

/// The word of ours in the first line, or nothing.
fn word(text: &str) -> &str {
    let line = text.lines().next().unwrap_or_default();
    let Some(at) = line.find("rq-") else {
        return "";
    };
    let end = line[at..].find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
    &line[at..end.map_or(line.len(), |end| at + end)]
}

/// The word of each write, and the message it is of.
fn tokens(db: &Connection) -> HashMap<String, Id> {
    let mut all = db
        .prepare("SELECT token, message FROM message_writes")
        .unwrap();
    let row = |r: &rusqlite::Row| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?));
    let rows = all.query_map([], row).unwrap().map(Result::unwrap);
    rows.map(|(token, of)| {
        let line = Token(token.cast_unsigned()).line();
        (word(&line).to_owned(), Id(of.cast_unsigned()))
    })
    .collect()
}

/// Runs `life`, and says what happened in it when it fails.
fn told_when_it_fails(seed: u64, life: impl FnOnce(&mut Life)) {
    let mut one = Life::new(seed);
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| life(&mut one)));
    if let Err(why) = failed {
        eprintln!("life {seed}:\n{}", one.log.join("\n"));
        std::panic::resume_unwind(why);
    }
}

#[test]
fn whatever_happens_a_request_is_filed_once_and_told_truly() {
    let some = |part| (1..=LIVES).filter(move |seed| seed % 4 == part);
    let said: Vec<String> = std::thread::scope(|s| {
        let parts: Vec<_> = (0..4)
            .map(|part| s.spawn(move || some(part).flat_map(lived).collect::<Vec<_>>()))
            .collect();
        let ended = parts.into_iter().map(|part| part.join().unwrap());
        ended.flatten().collect()
    });
    // Each thing that can be told was told in some life.
    for kind in KINDS {
        assert!(said.iter().any(|text| text.contains(kind)), "{kind}");
    }
}

/// One life, and all that was told in it.
fn lived(seed: u64) -> Vec<String> {
    let mut said = Vec::new();
    told_when_it_fails(seed, |life| {
        for _ in 0..STEPS {
            life.step();
            // Two things may happen before anybody looks.
            if life.dice.one_in(3) {
                life.step();
            }
            if life.dice.one_in(2) {
                life.swap();
            }
            life.pass(true);
        }
        life.ends();
        said.extend(life.said.drain(..).map(|(_, text)| text));
    });
    said
}

/// All that a comment can say.
const KINDS: [&str; 9] = [
    "Held by",
    "is merged",
    "said no",
    "ended without a change",
    "is open again",
    "goes on in another issue",
    "takes no requests",
    "No longer needed",
    "was not filed",
];

/// Many drafts that nobody pressed. All are judged in the end, no pass makes
/// more calls than it may, and then they cost nothing.
#[test]
fn many_drafts_stay_under_the_bound() {
    const DRAFTS: u64 = 120;
    told_when_it_fails(1, |life| {
        life.all = Industry::of(
            |web| (3..=DRAFTS).fold(web.private(), |web, n| web.ticket(n, |t| t)),
            |port| port,
        );
        life.hidden = HashSet::from([life.behind[0]]);
        life.all.policy.limits.open = 999;
        life.all.policy.limits.a_day = 999;
        for n in 1..=DRAFTS {
            life.all.put(&request(n));
        }
        life.drafts_cost_nothing();
        let all = life.all.store().undecided().unwrap().read;
        let asks = all.iter().filter(|m| matches!(m.fate, Fate::Asks(_)));
        assert_eq!(asks.count() as u64, DRAFTS);
        let calls = life.all.web.site.requests() + life.all.port.site.requests();
        assert_eq!(calls, 0);
    });
}
