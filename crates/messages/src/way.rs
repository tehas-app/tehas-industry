//! The one place that decides whether a message goes. It asks each rule in
//! turn, and only then what the owner answered.

use sha2::Digest;
use tehas_ports::Sha256;

use crate::{
    Body, DoneWhen, FactoryName, Kind, Login, Put, Receiver, Refusal, Request, RequestLimits,
    Seconds, Sender, Side, Sides, TicketRef, Verdict, Why, may_go_on,
};

/// The owner's answers. Nothing else in the workspace holds one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub agents: Agents,
    pub private: PrivateLine,
    /// Read by the pass alone.
    pub done: OnDone,
    /// Given to [`crate::within`].
    pub limits: RequestLimits,
}

/// Whether an agent's request is filed without a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agents {
    AfterPress,
    Alone,
}

/// What asks a person where a repository is private. That a private one's
/// words need a person on their way to a public one is no answer of the
/// owner's: [`may_cross`] says so before this is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrivateLine {
    EveryCrossingAsks,
    /// A request between two private sides goes. A note or an answer asks.
    RequestsAsWritten,
    AsWritten,
}

/// What the asking ticket does when its request is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDone {
    /// It gets a comment, and waits for a person.
    Comment,
    /// It goes on alone.
    Release,
}

impl Policy {
    /// What the owner answered, on 2026-12-27: an agent's request goes alone,
    /// but from a private repository to a public one. That was said of
    /// requests, so an agent's note where a side is private still asks. What
    /// was not answered has its careful value: what the asking ticket does
    /// when its request is done, and the limits.
    pub const OWNER_ANSWERS: Policy = Policy {
        agents: Agents::Alone,
        private: PrivateLine::RequestsAsWritten,
        done: OnDone::Comment,
        limits: RequestLimits { open: 1, a_day: 1 },
    };
}

/// Who can read a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Private,
}

/// What a factory takes from others, by its settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inbox {
    pub from: Vec<FactoryName>,
    pub kinds: Vec<Kind>,
    /// Whether a request may ask for the front of the queue.
    pub express: bool,
}

/// What was read of a person when they pressed. None was not read, which is
/// no right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    /// May approve work in the factory that asks.
    pub approves_asking: Option<bool>,
    /// May approve work in the asked factory, or in the one a note is for.
    pub approves_asked: Option<bool>,
    /// Can read the asked factory's repository.
    pub reads_asked: Option<bool>,
}

/// The sum of a text as it is sent: its title and its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSum(Sha256);

/// A person's yes to one exact text. `by` is the account the site gives for
/// the session, whose kind is a person: a login alone does not tell one from
/// an app of the same name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub by: Login,
    pub at: Seconds,
    pub sum: TextSum,
    pub rights: Rights,
    /// The two repositories, as the person was shown them. A sender's that
    /// was not public when the message was put is to be shown as private: the
    /// words are of then, and the press does not count otherwise.
    pub from: Side,
    pub to: Side,
}

/// A message, with all that was read to decide on it.
#[derive(Clone, Copy, Debug)]
pub struct Sending<'a> {
    pub put: &'a Put,
    /// The receiving factory's. None: it has none.
    pub inbox: Option<&'a Inbox>,
    /// The open request that an answer answers.
    pub request: Option<&'a Request>,
    /// The two sides when the message was put. Its words are of then: those
    /// of a private repository stay private when the factory works on a public
    /// one later. What was not known then counts as private.
    pub put_in: &'a Sides,
    /// The two sides now. A sender with no repository, such as the program
    /// manager, counts as private as soon as one factory is.
    pub now: &'a Sides,
    /// Whether the two factories work on one repository.
    pub same_repository: bool,
    /// What [`crate::chain`] gave for the asking ticket.
    pub chain: &'a [FactoryName],
    pub press: Option<&'a Press>,
    /// The sum of the text that is to be sent now.
    pub sum: &'a TextSum,
}

/// What [`reaches`] said of one message, sent between two sides. Only
/// [`reaches`] makes one, so a message cannot be kept without the question.
///
/// It counts for one put, right after it was asked. It says nothing of later:
/// the delivery asks [`way`] again with fresh reads.
///
/// ```
/// fn copied<T: Clone>() {}
/// copied::<messages::Put>();
/// ```
///
/// ```compile_fail
/// fn copied<T: Clone>() {}
/// copied::<messages::Reach>();
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct Reach {
    put: Put,
    sides: Sides,
    said: Result<(), Refusal>,
}

impl Reach {
    pub fn said(&self) -> &Result<(), Refusal> {
        &self.said
    }

    /// Whether it was asked of this very message, its sender and its receiver
    /// among it, between these two sides.
    pub fn is_of(&self, put: &Put, sides: &Sides) -> bool {
        self.put == *put && self.sides == *sides
    }
}

/// Whether the message goes, waits for a person or is refused. The first
/// refusal counts, and after the refusals the first reason to ask.
pub fn way(a: &Sending, policy: &Policy) -> Verdict {
    if let Err(why) = taken(a, has_rights(a)) {
        return Verdict::Refuse(why);
    }
    let crossing = crossing(a);
    if !matches!(crossing, Verdict::Refuse(_))
        && let Err(why) = fits(a)
    {
        return Verdict::Refuse(why);
    }
    let ask = match crossing {
        Verdict::Refuse(why) => return Verdict::Refuse(why),
        Verdict::AskPerson(why) => Some(why),
        Verdict::Take => match goes_on(a) {
            Verdict::AskPerson(why) => Some(why),
            _ => asks(a, policy),
        },
    };
    match ask {
        Some(why) if !pressed(a) => Verdict::AskPerson(why),
        _ => Verdict::Take,
    }
}

/// Whether the message can reach the receiver at all. Whoever puts one asks
/// this first, before the limits and before what was sent earlier: a sender
/// that may not reach a factory hears the same of it, whatever is true of
/// it. A person's rights are asked for when they press, and hang on no
/// receiver's settings.
pub fn reaches(a: &Sending) -> Reach {
    Reach {
        put: a.put.clone(),
        sides: a.now.clone(),
        said: reached(a),
    }
}

fn reached(a: &Sending) -> Result<(), Refusal> {
    taken(a, true)?;
    match crossing(a) {
        Verdict::Refuse(why) => Err(why),
        _ => fits(a),
    }
}

/// The table: which sender may say what to whom.
pub fn may_put(a: &Sending) -> Result<(), Refusal> {
    taken(a, has_rights(a))?;
    fits(a)
}

/// What is said of a request that the receiver takes from this sender, and
/// that is not to be filed all the same.
fn fits(a: &Sending) -> Result<(), Refusal> {
    match a.put.body {
        Body::Request { .. } if a.same_repository => Err(Refusal::OwnFactory),
        Body::Request {
            done: DoneWhen::Released,
            ..
        } => Err(Refusal::NoReleaseYet),
        _ => Ok(()),
    }
}

/// What the visibility of the two sides says to the message: that of now,
/// and for words that were not public when they were put, that of a private
/// sender too.
fn crossing(a: &Sending) -> Verdict {
    if !crosses(a.put) {
        return Verdict::Take;
    }
    let cross = |from| may_cross(a.put.kind(), &a.put.by, from, a.now.to.seen);
    let now = cross(a.now.from.seen);
    if words_public(a) || matches!(now, Verdict::Refuse(_)) {
        return now;
    }
    match cross(Some(Visibility::Private)) {
        Verdict::Take => now,
        stricter => stricter,
    }
}

/// Whether everybody could read the sender's repository when the message was
/// put, and can now.
fn words_public(a: &Sending) -> bool {
    let public = Some(Visibility::Public);
    a.put_in.from.seen == public && a.now.from.seen == public
}

/// The table, for a person with or without the rights that it takes.
fn taken(a: &Sending, rights: bool) -> Result<(), Refusal> {
    let lists = |kind, from: &FactoryName| {
        a.inbox
            .is_some_and(|i| i.from.contains(from) && i.kinds.contains(&kind))
    };
    if matches!(&a.put.by, Sender::Person { login, .. } if login.is_app()) {
        return Err(Refusal::NotTaken);
    }
    let allowed = match (&a.put.body, &a.put.to) {
        (Body::Note { .. }, Receiver::Factory(to)) => match &a.put.by {
            Sender::Operator | Sender::Industry | Sender::ProgramManager => true,
            Sender::ProjectManager(own) if own == to => a.inbox.is_some(),
            Sender::Cycle(TicketRef { factory: own, .. })
            | Sender::Millwright(own)
            | Sender::ProjectManager(own) => own != to && lists(Kind::Note, own),
            Sender::Person { .. } => a.inbox.is_some() && rights,
        },
        (Body::Note { .. }, Receiver::Operator) => matches!(
            a.put.by,
            Sender::Millwright(_)
                | Sender::ProjectManager(_)
                | Sender::ProgramManager
                | Sender::Industry
        ),
        (Body::Note { .. }, Receiver::ProgramManager) => {
            matches!(a.put.by, Sender::ProjectManager(_))
        }
        (Body::Request { .. }, Receiver::Factory(to)) => {
            let (Some(own), Some(ticket)) = (a.put.by.factory(), &a.put.about) else {
                return Err(Refusal::NotTaken);
            };
            let of_own = match &a.put.by {
                Sender::Cycle(works_on) => works_on == ticket,
                _ => *own == ticket.factory,
            };
            if !of_own {
                return Err(Refusal::NotTaken);
            }
            if own == to {
                return Err(Refusal::OwnFactory);
            }
            let person = matches!(a.put.by, Sender::Person { .. });
            lists(Kind::Request, own) && (!person || rights)
        }
        // An answer asks no list: it goes because its request stands open.
        (Body::Answer { request, .. }, Receiver::Ticket(to)) => {
            let Some(open) = a.request else {
                return Err(Refusal::NotTaken);
            };
            let its_own = open.id == *request && open.asking == *to && !open.state.ended();
            its_own
                && match &a.put.by {
                    Sender::Industry => true,
                    Sender::ProjectManager(own) => *own == open.to,
                    Sender::Person { .. } => rights,
                    _ => false,
                }
        }
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(Refusal::NotTaken)
    }
}

/// What the visibility of the two sides says to a message of `by`. It gets no
/// [`Policy`], so no answer of the owner's loosens it. A side that was not
/// read counts as the stricter of the two it could be.
pub fn may_cross(
    kind: Kind,
    by: &Sender,
    from: Option<Visibility>,
    to: Option<Visibility>,
) -> Verdict {
    use Visibility::{Private, Public};
    let read = |side: Option<Visibility>| match side {
        Some(Public) => &[Public][..],
        Some(Private) => &[Private],
        None => &[Public, Private],
    };
    let (mut refused, mut asks, mut goes) = (false, false, false);
    for from in read(from) {
        for to in read(to) {
            match (from, to) {
                // Fixed words, or a person's on the industry's own host.
                _ if matches!(by, Sender::Industry | Sender::Operator) => goes = true,
                (Public, Public) | (Private, Private) => goes = true,
                // The private side asked, and knows whom.
                (Public, Private) if kind == Kind::Answer => goes = true,
                (Public, Private) => refused = true,
                (Private, Public) => match (kind, by) {
                    (Kind::Request, _) | (_, Sender::Person { .. }) => asks = true,
                    _ => refused = true,
                },
            }
        }
    }
    match (refused, asks, goes) {
        (true, false, false) => Verdict::Refuse(Refusal::NotTaken),
        (true, _, _) => Verdict::Refuse(Refusal::SideNotRead),
        (false, true, _) => Verdict::AskPerson(Why::PrivateToPublic),
        (false, false, _) => Verdict::Take,
    }
}

/// Whether a message leaves the factory it was put in.
fn crosses(put: &Put) -> bool {
    match &put.to {
        Receiver::Factory(to) => put.by.factory() != Some(to),
        Receiver::Ticket(_) => true,
        Receiver::ProgramManager | Receiver::Operator => false,
    }
}

/// What the chain of a request says to one more factory.
fn goes_on(a: &Sending) -> Verdict {
    match (&a.put.body, &a.put.to) {
        (Body::Request { .. }, Receiver::Factory(to)) => may_go_on(a.chain, to, &a.put.by),
        _ => Verdict::Take,
    }
}

/// Why a person is asked though the rules would let the message go: the
/// owner's answers, and a person's message whose text is not the one they
/// pressed for.
fn asks(a: &Sending, policy: &Policy) -> Option<Why> {
    match a.put.by {
        Sender::Person { .. } => return Some(Why::PressedOther),
        Sender::Industry | Sender::Operator => return None,
        _ => {}
    }
    let same = a.put_in.from.is_that(&a.now.from) && a.put_in.to.is_that(&a.now.to);
    if crosses(a.put) && !same {
        return Some(Why::OtherRepository);
    }
    if a.put.kind() == Kind::Request && policy.agents == Agents::AfterPress {
        return Some(Why::AgentsAsk);
    }
    let public = Some(Visibility::Public);
    let private_side = crosses(a.put) && (a.now.from.seen != public || a.now.to.seen != public);
    let asks = match policy.private {
        PrivateLine::EveryCrossingAsks => true,
        PrivateLine::RequestsAsWritten => a.put.kind() != Kind::Request,
        PrivateLine::AsWritten => false,
    };
    (private_side && asks).then_some(Why::PrivateSide)
}

/// Whether a person who may said yes to this very text, for repositories
/// that keep it at least as close as they do now.
fn pressed(a: &Sending) -> bool {
    has_rights(a)
        && a.press
            .is_some_and(|p| p.sum == *a.sum && (!crosses(a.put) || covers(p, a)))
}

/// Whether the person was shown these two repositories, and what they were
/// shown of who reads them was no better than what
/// they are now. A side that is not known is taken as the worse one now. At
/// the press it was shown as such: a receiver counts as public then, and of a
/// sender the person did not know that the words are private.
fn covers(press: &Press, a: &Sending) -> bool {
    let private = Some(Visibility::Private);
    let these = press.from.is_that(&a.now.from) && press.to.is_that(&a.now.to);
    let words = press.from.seen == private || words_public(a);
    let readers = press.to.seen != private || a.now.to.seen == private;
    these && words && readers
}

/// Whether the person who pressed may let this message go. For a person's own
/// message it is that person. An app's press is none.
fn has_rights(a: &Sending) -> bool {
    let Some(press) = a.press.filter(|p| !p.by.is_app()) else {
        return false;
    };
    let person = match &a.put.by {
        Sender::Person { login, .. } if *login != press.by => return false,
        Sender::Person { .. } => true,
        _ => false,
    };
    let yes = |right: Option<bool>| right == Some(true);
    match a.put.kind() {
        Kind::Answer => yes(press.rights.approves_asked),
        Kind::Note if person => yes(press.rights.approves_asked),
        Kind::Note | Kind::Request => {
            yes(press.rights.approves_asking) && yes(press.rights.reads_asked)
        }
    }
}

impl TextSum {
    pub fn of(title: &str, body: &str) -> TextSum {
        // The length keeps the end of the title from being the body's start.
        let text = format!("{}\n{title}{body}", title.len());
        let sum = sha2::Sha256::digest(text.as_bytes());
        let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
        TextSum(Sha256::new(hex).expect("a sha-256 is 64 hex digits"))
    }

    /// A sum that was kept.
    pub fn kept(sum: Sha256) -> TextSum {
        TextSum(sum)
    }

    pub fn sha256(&self) -> &Sha256 {
        &self.0
    }
}
