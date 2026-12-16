//! A parked issue as the rules' tests write it, and the `WorkItem` tehas's
//! ports give for it on GitHub: one item, ticket and blueprint, its
//! comments the blueprint's. A comment's markers are the ports' typed ones:
//! the fixture names them beside the comment with [`marked`], and the read
//! gives them as a site's read gives them. The adapter's reader of marker
//! text is gone with unit I-P5t; no port reads marker words yet, so the
//! laws that pinned that reader stand red in `.tehas/riphub-red.list`
//! until the marker text read of DS5 brings it back (I-P4b). The hold
//! fixtures take their markers as typed objects since unit I-P6.
//!
//! Who an account is goes by the factory of the test: millwright's login
//! is `Ours`, the factory's own App's and any `[bot]` a Bot, anyone else a
//! person, as GitHub types them.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::OnceLock;

use millwright::facts::Factory;
use millwright::marker::{self, Action, Park};
use queue::login::{login_fold, same_login};
use tehas_ports::{
    Account, AccountKind, At, Blueprint, BlueprintNo, Comment as PortComment, CommentId, Happened,
    Login, Mark, Marker, Marks, Realm, Revision, Site, Ticket, TicketDigest, TicketEvent,
    TicketKey, TicketState, Took, WebLink, WorkItem,
    fake::{FakeSite, World},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    Labeled(String),
    Unlabeled(String),
    Renamed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub actor: String,
    pub at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: u64,
    pub author: String,
    pub at: String,
    pub edited_at: Option<String>,
    pub editor: Option<String>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub number: u64,
    pub open: bool,
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    /// When the body was last edited, if ever.
    pub edited_at: Option<String>,
    /// Oldest first.
    pub events: Vec<Event>,
    /// Oldest first.
    pub comments: Vec<Comment>,
}

/// A time of the tests, `YYYY-MM-DDTHH:MM:SSZ`.
pub fn at(text: &str) -> At {
    let t = chrono::DateTime::parse_from_rfc3339(text).expect("a test's time");
    At::new(t.timestamp())
}

/// `login`'s account, as GitHub types it for the factory `f`.
pub fn account(login: &str, f: &Factory) -> Account {
    let kind = if same_login(login, &f.me) {
        AccountKind::Ours
    } else if same_login(login, &f.bot) || login.ends_with("[bot]") {
        AccountKind::Bot
    } else {
        AccountKind::Person
    };
    let mut a = Account::new(Realm::CodeHost, Login::new(login_fold(login)), kind);
    a.id = Some(tehas_ports::AccountId::new(format!(
        "id-{}",
        login_fold(login)
    )));
    a
}

fn link(n: u64) -> WebLink {
    WebLink::new(format!("https://github.com/acme/web/issues/{n}")).expect("a link")
}

/// The site the tests take their words from: the fake's own naming, which
/// is what the ports' word map holds.
fn word_site() -> &'static FakeSite {
    static SITE: OnceLock<FakeSite> = OnceLock::new();
    SITE.get_or_init(|| FakeSite::new(&World::new()))
}

/// The word to mark map of [`word_site`], built once.
fn marks() -> &'static Marks {
    static MAP: OnceLock<Marks> = OnceLock::new();
    MAP.get_or_init(|| Marks::open(word_site()))
}

/// The word the site names `mark` with: the label a fixture gives when it
/// means that mark, as the site that owns the words names it (the rule of
/// the host, #3325).
pub fn word(mark: &Mark) -> String {
    word_site().mark_name(mark)
}

/// The mark `label` is, as the ports' word map reads it at the site: the
/// mark of the closed list the site names the word with, a project's own
/// name else, and no mark's word refused as Unknown.
pub fn mark_of(label: &str) -> Mark {
    marks().word(label).unwrap_or(Mark::Unknown)
}

thread_local! {
    /// The typed markers a comment's body stands for, as a site's read
    /// gives them for it. The fixture names them with [`marked`] beside
    /// the body it will give the comment; a body given none reads as one
    /// with no markers. A fixture that still quotes 1.x marker text
    /// registers none, and its marker laws stand red until the marker
    /// text read comes back with DS5's port read.
    static MARKED: RefCell<BTreeMap<String, Vec<Marker>>> = const { RefCell::new(BTreeMap::new()) };
}

/// The markers a comment of this body carries, as a site's read gives them.
pub fn marked(body: &str, markers: &[Marker]) {
    MARKED.with(|m| m.borrow_mut().insert(body.to_owned(), markers.to_vec()));
}

/// The markers given for `body`.
pub fn given(body: &str) -> Vec<Marker> {
    MARKED.with(|m| m.borrow().get(body).cloned().unwrap_or_default())
}

/// The markers 1.0 or the adapter's writer put in `text` of issue `n`.
/// The adapter's reader of marker words was cut with unit I-P5t and no
/// port reads one yet: the laws that pinned the reader stand red beside
/// this stub until the marker text read of DS5 comes back (I-P4b). Only
/// those laws call this.
pub fn markers(_text: &str, _n: u64) -> Vec<Marker> {
    Vec::new()
}

/// The text 1.0 wrote, and the adapter's writer writes, for millwright's
/// decision on `issue`.
pub fn line(issue: u64, action: Action) -> String {
    format!(
        "<!-- tehas:millwright issue={issue} action={} -->",
        action.word()
    )
}

/// The decision a text carries for issue `n`: see [`markers`].
pub fn decision_of(text: &str, n: u64) -> Option<Action> {
    marker::decision(&markers(text, n), n)
}

/// The park a text carries for issue `n`: see [`markers`].
pub fn park_of(text: &str, n: u64) -> Option<Park> {
    markers(text, n).iter().find_map(|m| match m {
        Marker::Park(p) if p.blueprint.get() == n => Some(Park::of(p)),
        _ => None,
    })
}

/// Whether a text carries one of millwright's markers: see [`markers`].
pub fn is_millwrights(text: &str, n: u64) -> bool {
    markers(text, n).iter().any(marker::is_millwrights)
}

/// `issue` as tehas's ports give it, for factory `f`.
pub fn item(issue: &Issue, f: &Factory) -> WorkItem {
    let n = NonZeroU64::new(issue.number).expect("an issue number");
    let key = TicketKey::Number(n);
    let first = issue
        .events
        .first()
        .map(|e| at(&e.at))
        .unwrap_or(At::new(0));
    let state = if issue.open {
        TicketState::Open
    } else {
        TicketState::Closed(tehas_ports::CloseReason::Done)
    };
    let mut digest = TicketDigest::new(
        key,
        state,
        first,
        first,
        Revision::new("r"),
        link(issue.number),
    );
    digest.title = issue.title.clone();
    digest.marks = issue.labels.iter().map(|l| mark_of(l)).collect();
    let mut ticket = Ticket::new(digest);
    ticket.text = issue.body.clone();
    let events: Vec<TicketEvent> = issue
        .events
        .iter()
        .map(|e| {
            let what = match &e.kind {
                EventKind::Labeled(l) => Happened::Marked(mark_of(l)),
                EventKind::Unlabeled(l) => Happened::Unmarked(mark_of(l)),
                EventKind::Renamed => Happened::Retitled {
                    from: String::new(),
                    to: issue.title.clone(),
                },
            };
            let mut ev = TicketEvent::new(what);
            ev.by = (!e.actor.is_empty()).then(|| account(&e.actor, f));
            ev.at = Some(at(&e.at));
            ev
        })
        .collect();
    ticket.history = took(events);
    let comments: Vec<PortComment> = issue
        .comments
        .iter()
        .map(|c| {
            let mut pc = PortComment::new(
                CommentId::new(c.id.to_string()),
                at(&c.at),
                Revision::new("c"),
                link(issue.number),
            );
            pc.author = (!c.author.is_empty()).then(|| account(&c.author, f));
            pc.editor = c.editor.as_deref().map(|e| account(e, f));
            pc.edited = c.edited_at.as_deref().map(at);
            pc.body = c.body.clone();
            pc.markers = given(&c.body);
            pc
        })
        .collect();
    let no = BlueprintNo::from(n);
    let mut blueprint = Blueprint::new(no, first, Revision::new("b"), link(issue.number));
    blueprint.title = issue.title.clone();
    blueprint.body = issue.body.clone();
    blueprint.open = issue.open;
    blueprint.edited = issue.edited_at.as_deref().map(at);
    blueprint.comments = took(comments);
    let mut item = WorkItem::new(ticket);
    item.blueprints = vec![blueprint];
    item
}

/// The comment millwright writes for `d`, as its text stands on GitHub:
/// its decision marker first, then the words, then the script's question's
/// mark when it asked one, as the adapter's writer places them (1.0's
/// places). The markers a site gives for the comment come from [`marked`],
/// not from this text.
pub fn written(d: &millwright::check::Decision, model: &str, by: &str) -> String {
    let mut text = format!(
        "{}\n{}",
        line(d.issue, d.action),
        millwright::render(d, model, by)
    );
    if let Some(key) = d.asked {
        text.push_str(&format!("\n<!-- tehas:millwright asked={key} -->"));
    }
    text
}

/// A whole list, as a read that took it all gives it.
fn took<T>(items: Vec<T>) -> Took<T> {
    let mut t = Took::default();
    t.items = items;
    t
}
