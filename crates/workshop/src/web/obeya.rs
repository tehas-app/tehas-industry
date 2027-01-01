//! Obeya's routes on one factory, `/annex/obeya/f/<factory>/...` on the landing
//! site (tehas-obeya's spec `2026-11-18-obeya.md`, "What Obeya asks
//! industry"). [`App::obeya_route`] has checked Obeya's key and the
//! person's frame session before any of these is reached; here the factory
//! must be one Obeya is on for.
//!
//! Every write but the mark of a filed problem is the person's, with their
//! token, through the same code the ticket page and the queue's drag use, so
//! the millwright and every page see an ordinary press. What one person's
//! chat holds never reaches another person's stream.

use std::collections::{BTreeMap, BTreeSet};

use queue::milestone::Version;
use queue::release::{self, CAP, Moved, Plan, Slot, Write};
use queue::{Order, Pin};

use super::streams::{Session, signed_out};
use super::*;
use factory_read::ReadError;
use port_site::targets::target_of;
use port_site::{callers, pass};
use tehas_ports::{Outcome, Ref, TargetName, TicketDigest, TicketKey};
use workshop_auth::Served as _;
use workshop_sync::CommentKey;
use workshop_sync::milestones::{Kind, Offer, Offers, Press, Pressed, Refused, Sites, Stage};
use workshop_sync::milestones::{Left, Planned, Why};
use workshop_sync::obeya as rules;
use workshop_sync::obeya::{KEY_REFUSED, NO_RELEASES};
use workshop_sync::open_work::Speaker;

/// What a comment on a ticket with an open millwright ask is told first:
/// posted, it would be taken as the answer.
pub const ASK_WAITS: &str = "The millwright waits for an answer here. \
     This comment will be taken as your answer.";
/// An Auto release apply whose board moved since its plan was made.
pub const PLAN_STALE: &str = "The releases changed since the plan was made. Look at the new plan.";
/// A move made on a board that has changed since the person saw it.
pub const BOARD_STALE: &str =
    "The releases changed since you last looked. Look at them again, and move it once more.";
/// A filing pressed again while GitHub may still be making the first one.
const FILING_UNDER_WAY: &str =
    "The last press may still be filing this ticket. Look for it before pressing File again.";
/// A comment with this key was pressed and has no url yet, inside the
/// pending window: its press may still be on its way, so the repeat posts
/// nothing. Past the window the claim is taken over and a press may go.
pub const KEY_ON_WAY: &str = "The comment with that key is already on its way.";
/// How long an Obeya comment key may be, in bytes once trimmed.
pub(super) const COMMENT_KEY_MAX: usize = 200;
/// A ticket the session console is asked of that is not open here.
const NO_OPEN_TICKET: &str = "There is no such open ticket here.";
/// A console the factory did not give.
const UNREAD_CONSOLE: &str = "The console could not be read.";
/// How long one read of the factory for the console may take.
const CONSOLE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
/// What a move says to a person the factory takes no work from.
const MAY_NOT_MOVE: &str = "Only the people this factory takes work from may change the order of \
     its work. Ask someone who may assign work here.";
const UNREAD_LIST: &str =
    "The list of people this factory takes work from could not be read. Nothing was moved.";
const UNREAD_QUEUE: &str = "The work order has not been read yet.";
const UNREAD_RELEASES: &str = "The releases have not been read yet.";
const NOT_MADE: &str = "The next release and the backlog are not both made yet.";
/// A prepare GitHub's state refused after the offer allowed it.
const PREPARE_REFUSED: &str = "The release cannot be prepared now. Look at the releases again.";
/// A press whose `version` is not one as the offer writes it.
const NOT_A_VERSION: &str = "The version has three numbers, as in 2.3.0.";
const NO_CURRENT: &str =
    "There is no current release before the first one. Move it to the next release.";
/// How long what GitHub said of a person's write access is used again, in
/// seconds.
const WRITERS_KEEP: i64 = 5 * 60;
/// The project's own mark a filed problem carries: the label `bug`, which
/// the queue's urgency reads (`queue::release`).
const PROBLEM: &str = "bug";

/// What a release route needs, as the workshop last read it.
struct Plans {
    r: rules::Releases,
    view: View,
    board: release::Board,
    chosen: BTreeMap<u64, u64>,
    /// The open tickets the last sync could not read, with why.
    left_out: BTreeMap<u64, String>,
    read_at: Option<i64>,
}

/// A refusal: its status and its sentence.
type Refusal = (StatusCode, String);

fn refusal(status: StatusCode, why: &str) -> Refusal {
    (status, why.to_owned())
}

/// When the sync read what it shows, and how long ago, as the queue says.
fn read_of(read_at: Option<i64>) -> (Value, Value) {
    let generated = read_at.and_then(|t| {
        chrono::DateTime::from_timestamp(t, 0)
            .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    });
    (
        json!(generated),
        json!(read_at.map(|t| now().saturating_sub(t).max(0))),
    )
}

/// The events a change of the workshop makes on an Obeya stream of factory
/// `f`: hints to read again. `queue` is filled in with the queue itself by
/// the caller.
fn hints(c: &Change, f: &str) -> Vec<(&'static str, Value)> {
    match c {
        Change::Queue(g) if g == f => vec![
            ("queue", Value::Null),
            ("tickets", json!({})),
            ("releases", json!({})),
        ],
        Change::Releases(g) if g == f => vec![("releases", json!({}))],
        Change::Ticket(g, n) if g == f => vec![("ticket", json!({ "issue": n }))],
        Change::Refill(g, release, tickets) if g == f => {
            vec![("refill", json!({ "release": release, "tickets": tickets }))]
        }
        _ => Vec::new(),
    }
}

/// The message a change makes on the Obeya stream of factory `f` when it is
/// an event of `f`: as tehas's events spec writes SSE for a stream of many
/// factories, `id: <source> <name> <key>`, `event: <name>` and the envelope
/// as `data`, `source` set. A page raises it as `tehas:<name>`. An event of
/// another factory, or without a source, makes none.
fn told(c: &Change, f: &str) -> Option<Bytes> {
    let Change::Event(e) = c else {
        return None;
    };
    if e.source.as_ref().is_none_or(|s| s.as_str() != f) {
        return None;
    }
    let id = wire::events::id(e)?;
    let data = serde_json::to_string(e).ok()?;
    Some(event(e.event.name().as_str(), Some(&id), &data))
}

/// The body as a JSON object, or the answer that says it is not one.
async fn object<B>(req: Request<B>) -> Result<Value, Box<Response<Out>>>
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let body = read_body(req).await?;
    serde_json::from_slice::<Value>(&body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| refuse(StatusCode::BAD_REQUEST, "the body is not a JSON object"))
}

/// The preview of a ticket's pull request: the open ones GitHub links, else
/// the one its `history` names, as the progress line finds it. Both reads of
/// the factory are the view's own.
fn preview_for(
    issue: &WorkItem,
    status: Option<&factory_api::Status>,
    history: Option<&[factory_api::Cycle]>,
) -> Value {
    let mut pulls = rules::item_open_pulls(issue);
    if pulls.is_empty() {
        pulls.extend(history.into_iter().flatten().rev().find_map(|c| {
            c.pr.as_deref()
                .and_then(workshop_sync::change_of_link)
                .map(|p| p.number())
        }));
    }
    rules::preview_of(super::previews_of(status).as_deref(), &pulls)
}

fn tickets_said(n: usize) -> String {
    if n == 1 {
        "1 ticket".to_owned()
    } else {
        format!("{n} tickets")
    }
}

/// The place of a press among those on a ticket, for as long as this is kept.
struct Place {
    _turn: Option<OwnedMutexGuard<Last>>,
    _there: There,
}

/// The place of `what`, a press from Obeya, among those on ticket `n` of `f`,
/// or the refusal of one that is on its way already: both would find the ticket
/// without the comment. It has the ticket's turn where that is free, so a press
/// of the pages waits for it, and waits for none itself. The answer of the press
/// before it is kept no longer then, since this one may change the ticket.
fn place_of(t: &Tickets, f: &str, n: u64, what: What) -> Result<Place, Box<Response<Out>>> {
    let there = t.turn(f, n).arrives(Arc::new(what));
    if there.behind_an_equal {
        return Err(refuse(StatusCode::CONFLICT, CUT_TAKEN));
    }
    let mut turn = there.turn_now();
    if let Some(last) = &mut turn {
        **last = None;
    }
    Ok(Place {
        _turn: turn,
        _there: there,
    })
}

impl App {
    /// Refused unless Obeya is on for `f` and the person may read its
    /// repository.
    async fn obeya_open(
        self: &Arc<Self>,
        f: &str,
        person: &auth::Person,
    ) -> Result<(), Box<Response<Out>>> {
        let Some(o) = self.obeya.get() else {
            return Err(refuse(StatusCode::UNAUTHORIZED, KEY_REFUSED));
        };
        let has_repo = lock(&self.board.known).repos.contains_key(f);
        if !o.serves(f) || !self.board.tabs.contains_key(f) || !has_repo {
            return Err(refuse(StatusCode::NOT_FOUND, o.not_on()));
        }
        self.obeya_reader(person, f).await
    }

    /// `req`, a press on `/annex/obeya/f/<rest>` of `person`, with its body
    /// whole. What lets a press in is asked before its body is read, and the
    /// caller asks it all again after ([`App::obeya_factory`]), so that no
    /// press goes on by an answer older than its body.
    pub(super) async fn obeya_whole<B>(
        self: &Arc<Self>,
        rest: &str,
        person: &auth::Person,
        req: Request<B>,
    ) -> Result<Request<Full<Bytes>>, Box<Response<Out>>>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let (f, tail) = rest.split_once('/').unwrap_or((rest, ""));
        self.obeya_open(f, person).await?;
        if ["queue", "releases/apply", "releases/move"].contains(&tail) {
            self.may_move(f, person)?;
        }
        let (max, time) = match tail {
            "report" => (debug_output::REPORT_REQUEST_MAX, BODY_TIME),
            _ => (BODY_MAX, PRESS_TIME),
        };
        let (parts, body) = req.into_parts();
        let mut sent = Request::new(body);
        *sent.headers_mut() = parts.headers.clone();
        let body = read_body_within(sent, max, time).await?;
        Ok(Request::from_parts(parts, Full::new(body)))
    }

    /// `/annex/obeya/f/<factory>/<rest>`, once the key and the session are known.
    pub(super) async fn obeya_factory<B>(
        self: Arc<Self>,
        method: &Method,
        rest: &str,
        req: Request<B>,
        person: auth::Person,
        session: String,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let parts: Vec<&str> = rest.split('/').collect();
        let Some((f, tail)) = parts.split_first() else {
            return not_found();
        };
        let f = *f;
        if let Err(r) = self.obeya_open(f, &person).await {
            return *r;
        }
        let by = By::annex(Some(person.counted_as()));
        let r = match (method, tail) {
            (&Method::GET, ["tickets"]) => Arc::clone(&self).obeya_tickets(f),
            (&Method::GET, ["queue"]) => match self.queue_json(f) {
                Ok(v) => json_answer(StatusCode::OK, &v),
                Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e),
            },
            (&Method::POST, ["queue"]) => self.obeya_move(f, &person, req).await,
            (&Method::GET, ["releases"]) => self.obeya_releases(&by, f).await,
            (&Method::GET, ["skills"]) => {
                self.skills_answer(&by, f, factory_api::ChatHost::Obeya)
                    .await
            }
            (&Method::POST, ["releases", "prepare"]) => {
                Arc::clone(&self).obeya_prepare(f, &person, req).await
            }
            (&Method::POST, ["releases", "release"]) => {
                Arc::clone(&self).obeya_release(f, &person, req).await
            }
            (&Method::POST, ["releases", "plan"]) => self.obeya_plan(f),
            (&Method::POST, ["releases", "apply"]) => self.obeya_apply(f, &person, req).await,
            (&Method::POST, ["releases", "move"]) => self.obeya_place(f, &person, req).await,
            (&Method::GET, ["ticket", n]) => self.obeya_ticket(f, n, &person).await,
            (&Method::GET, ["ticket", n, "entry", id]) => self.obeya_entry(f, n, id).await,
            (&Method::GET, ["ticket", n, "debug"]) => self.obeya_debug(f, n).await,
            (&Method::GET, ["report"]) => self.obeya_report_can(&person).await,
            (&Method::POST, ["report"]) => self.obeya_report(&person, req).await,
            (&Method::GET, ["ticket", n, "session"]) => {
                self.obeya_session(f, n, req.uri().query()).await
            }
            (&Method::POST, ["ticket", n, "act"]) => {
                let (f, n) = (f.to_owned(), (*n).to_owned());
                to_its_end(async move { self.obeya_act(&f, &n, &person, req).await }).await
            }
            (&Method::POST, ["ticket", n, "comment"]) => {
                let (f, n) = (f.to_owned(), (*n).to_owned());
                to_its_end(async move { self.obeya_comment(&f, &n, &person, req).await }).await
            }
            (&Method::POST, ["ticket", n, "withdraw"]) => {
                self.obeya_walk(f, n, ticket_acts::Walk::Withdraw, &person, req)
                    .await
            }
            (&Method::POST, ["ticket", n, "change"]) => {
                self.obeya_walk(f, n, ticket_acts::Walk::Change, &person, req)
                    .await
            }
            (&Method::POST, ["ticket", n, "text"]) => self.obeya_text(f, n, &person, req).await,
            (&Method::GET, ["activity"]) => self.obeya_activity(f, req.uri().query()),
            (&Method::POST, ["file"]) => self.obeya_file(f, &person, req).await,
            (&Method::GET, ["events"]) => {
                let events = Arc::clone(&self).obeya_events(f, session.clone());
                Arc::clone(&self).watched(events, person, Session::Frame(session), f)
            }
            _ => not_found(),
        };
        as_problem(r)
    }

    /// `/annex/obeya/f/<factory>/<rest>` asked by the annex as itself, with
    /// no person, once the key and its `factory.read` are known (#2271):
    /// the reads of a factory that are no one person's, for a factory the
    /// annex is on for. No person's token is used and no repository
    /// access is asked: the grant is the admin's word that the annex may
    /// read every factory it is on for.
    pub(super) async fn obeya_as_annex<B>(
        self: Arc<Self>,
        method: &Method,
        rest: &str,
        req: Request<B>,
    ) -> Response<Out> {
        let parts: Vec<&str> = rest.split('/').collect();
        let Some((f, tail)) = parts.split_first() else {
            return not_found();
        };
        let f = *f;
        let Some(o) = self.obeya.get() else {
            return error(StatusCode::UNAUTHORIZED, KEY_REFUSED);
        };
        if !o.serves(f) || !self.board.tabs.contains_key(f) {
            return error(StatusCode::NOT_FOUND, o.not_on());
        }
        let r = match (method, tail) {
            (&Method::GET, ["tickets"]) => Arc::clone(&self).obeya_tickets(f),
            (&Method::GET, ["queue"]) => match self.queue_json(f) {
                Ok(v) => json_answer(StatusCode::OK, &v),
                Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e),
            },
            (&Method::GET, ["releases"]) => self.obeya_releases(&By::annex(None), f).await,
            (&Method::GET, ["activity"]) => self.obeya_activity(f, req.uri().query()),
            _ => not_found(),
        };
        as_problem(r)
    }

    /// Refused unless the person may read `f`'s repository, as `/annex/obeya/who`
    /// answers `can_read`, from what GitHub said of them lately. Obeya
    /// checks this too; here it is checked again, so a route never answers
    /// for a repository the person cannot see. What GitHub cannot tell
    /// refuses as well, and a sign-in it no longer takes ends
    /// ([`App::refused_by_provider`]), as `/annex/obeya/who` does.
    async fn obeya_reader(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
    ) -> Result<(), Box<Response<Out>>> {
        Self::shown(self.right_to(person, f).await)
    }

    /// Whether a comment of `login` on `repo` would be taken as the answer to
    /// an open millwright ask: they may write to it, by the same lookup
    /// [`App::writers`] makes. Where GitHub cannot tell, it counts, so the
    /// person is asked first rather than answer without knowing.
    async fn would_answer(&self, repo: &str, login: &str) -> bool {
        let one = BTreeSet::from([login.to_ascii_lowercase()]);
        let (writers, unknown) = self.kept_writers(repo, &one);
        if unknown.is_empty() {
            return !writers.is_empty();
        }
        let l = login.to_ascii_lowercase();
        match self.may_write(repo, &l).await {
            Ok(w) => {
                lock(&self.writers).insert((repo.to_owned(), l), (now(), w));
                w
            }
            Err(e) => {
                eprintln!("industry-workshop: {repo}: write access of {l}: {e}");
                true
            }
        }
    }

    /// Whether `login` may write to `repo`: their standing on it, read as
    /// the App through the factory's site, is Write or above, as 1.x's
    /// collaborator permission said `write` or `admin` (Identity::standing,
    /// I4 slice 20b). The millwright takes only such a person's comment as
    /// the answer to its ask (millwright's `run.rs`). A login GitHub has no
    /// account of, or no standing for, may not.
    async fn may_write(&self, repo: &str, login: &str) -> Result<bool, String> {
        let t = self
            .tickets
            .get()
            .ok_or("no factory's tickets are read here")?;
        let site = t
            .setups
            .values()
            .find(|s| s.repo == repo)
            .and_then(|s| t.sites.get(&s.factory))
            .cloned()
            .ok_or_else(|| format!("no site reaches {repo}"))?;
        let login = login.to_owned();
        pass::blocking(&site, callers::WORKSHOP_PAGE, move |h| {
            let mut who = h.identity(&tehas_ports::Actor::Ours(tehas_ports::Scope::Read))?;
            Ok(queue::login::is_login(&login)
                && workshop_sync::standing_of(&mut *who, &login)? >= tehas_ports::Standing::Write)
        })
        .await
        .map_err(|o| workshop_sync::open_work::outcome_clause(&o, Speaker::Operator))
    }

    /// Of `logins`, those GitHub said recently may write to `repo`, and
    /// those it has not been asked about lately.
    fn kept_writers(
        &self,
        repo: &str,
        logins: &BTreeSet<String>,
    ) -> (BTreeSet<String>, BTreeSet<String>) {
        let kept = lock(&self.writers);
        let at = now();
        let mut writers = BTreeSet::new();
        let mut unknown = BTreeSet::new();
        for l in logins {
            match kept.get(&(repo.to_owned(), l.clone())) {
                Some((t, w)) if ticket_acts::within(*t, at, WRITERS_KEEP) => {
                    if *w {
                        writers.insert(l.clone());
                    }
                }
                _ => {
                    unknown.insert(l.clone());
                }
            }
        }
        (writers, unknown)
    }

    /// Of `logins`, those that may write to `repo`, asked of GitHub where
    /// not known lately. A login GitHub could not answer for counts as not
    /// writing, and is asked again next time.
    async fn writers(&self, repo: &str, logins: &BTreeSet<String>) -> BTreeSet<String> {
        let (mut writers, unknown) = self.kept_writers(repo, logins);
        for l in unknown {
            match self.may_write(repo, &l).await {
                Ok(w) => {
                    lock(&self.writers).insert((repo.to_owned(), l.clone()), (now(), w));
                    if w {
                        writers.insert(l);
                    }
                }
                Err(e) => eprintln!("industry-workshop: {repo}: write access of {l}: {e}"),
            }
        }
        writers
    }

    /// The millwright's and the factory's logins of `f`, from its ticket
    /// setup. Without one, no comment is the machine's and no ask is open.
    fn machine(&self, f: &str) -> rules::Machine {
        self.tickets
            .get()
            .and_then(|t| t.setups.get(f))
            .map(|s| s.machine.clone())
            .unwrap_or_default()
    }

    /// Whether `f`'s tickets are managed by industry.
    fn managed(&self, f: &str) -> bool {
        self.tickets
            .get()
            .and_then(|t| t.setups.get(f))
            .is_some_and(TicketSetup::managed)
    }

    /// `GET .../tickets`: every open ticket as the last sync read it, with
    /// its state, no GitHub call. Before the first sync the list is empty
    /// and `generatedAt` null: unread, never guessed. An open ticket the
    /// sync could not read is no row: `left_out` lists it, with why.
    ///
    /// Whether an ask is answered takes the commenters' write access as
    /// last read; one not read yet counts as not answering, and is read in
    /// the background, after which the list is read again. A ticket's
    /// preview is from the factory's status as last read, read again
    /// behind when it is old.
    fn obeya_tickets(self: Arc<Self>, f: &str) -> Response<Out> {
        let Some(tab) = self.board.tabs.get(f) else {
            return not_found();
        };
        let managed = self.managed(f);
        let machine = self.machine(f);
        let previews = self.kept_previews(f);
        let stored = match self.store.order(f) {
            Ok(o) => o,
            Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, &e),
        };
        let repo = lock(&self.board.known)
            .repos
            .get(f)
            .cloned()
            .unwrap_or_default();
        let s = lock(&tab.synced);
        let logins: BTreeSet<String> = s
            .open
            .iter()
            .flat_map(|(n, issue)| rules::item_ask_candidates(issue, *n, &machine))
            .collect();
        let (writers, unknown) = self.kept_writers(&repo, &logins);
        let tickets: Vec<Value> = match &s.view {
            None => Vec::new(),
            Some(view) => {
                let order = queue::reconcile(&stored, view);
                let rows = rules::Rows {
                    view,
                    order: &order,
                    next: &s.next,
                    managed,
                    machine: &machine,
                    writers: &writers,
                    previews: previews.as_deref(),
                };
                s.open
                    .iter()
                    .map(|(n, issue)| rules::ticket_row(*n, issue, &rows))
                    .collect()
            }
        };
        if !unknown.is_empty() {
            let app = Arc::clone(&self);
            let f = f.to_owned();
            tokio::spawn(async move {
                let found = app.writers(&repo, &unknown).await;
                if !found.is_empty() {
                    let _ = app.board.changes.send(Change::Queue(f));
                }
            });
        }
        let (generated, age) = match &s.view {
            Some(_) => read_of(s.read_at),
            None => (Value::Null, Value::Null),
        };
        let mut v = json!({
            "factory": f,
            "managed": managed,
            "generatedAt": generated,
            "age": age,
            "tickets": tickets,
        });
        // Before the first sync nothing is read, so nothing is left out.
        if s.view.is_some() {
            rules::put_left_out(
                &s.left_out,
                |n| s.open.contains_key(&n),
                |key, left| {
                    v[key] = json!(left);
                },
            );
        }
        json_answer(StatusCode::OK, &v)
    }

    /// Whether `person` may move `f`'s work, in its order or between its
    /// releases: one the factory takes work from, as on the queue's own page.
    /// Asked before a word of the move is read, and of a pull on the Milestones
    /// page. A list that is not kept here says so, and is no word on the
    /// person.
    pub(super) fn may_move(
        &self,
        f: &str,
        person: &auth::Person,
    ) -> Result<(), Box<Response<Out>>> {
        let kept = |t: &Tickets| t.setups.contains_key(f);
        if !self.tickets.get().is_some_and(kept) {
            return Err(refuse(StatusCode::BAD_GATEWAY, UNREAD_LIST));
        }
        if self.allowed(f, &person.login) {
            return Ok(());
        }
        Err(refuse(StatusCode::FORBIDDEN, MAY_NOT_MOVE))
    }

    /// `POST .../queue`: a move in the work order as the person, as a drag on
    /// the queue makes it, named by their login.
    async fn obeya_move<B>(&self, f: &str, person: &auth::Person, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        if let Err(r) = self.may_move(f, person) {
            return *r;
        }
        let Some(tab) = self.board.tabs.get(f) else {
            return not_found();
        };
        let body = match read_body(req).await {
            Ok(b) => b,
            Err(r) => return *r,
        };
        let Ok(m) = serde_json::from_slice::<Move>(&body) else {
            return error(StatusCode::BAD_REQUEST, "the body is not a queue move");
        };
        let note = {
            let _moves = tab.moves.lock().await;
            let view = match self.synced_view(f) {
                Ok(v) => v,
                Err((status, why)) => return error(status, &why),
            };
            let order = match self.store.order(f) {
                Ok(o) => queue::keep(&o, &view),
                Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, &e),
            };
            let after = match queue::apply(&order, &view, &m) {
                Ok(a) => a,
                Err(why) => return error(StatusCode::CONFLICT, &why),
            };
            if let Err(e) = self.store.set_order(f, &after) {
                return error(StatusCode::INTERNAL_SERVER_ERROR, &e);
            }
            format!(
                "{} {}",
                person.login,
                lower_first(&queue::describe(&m, &after, &view))
            )
        };
        self.moved(f, &note, false);
        match self.queue_json(f) {
            Ok(v) => json_answer(StatusCode::OK, &v),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e),
        }
    }

    /// Tells the millwright's chat and its session of a person's move, and
    /// every stream of the factory. `releases` wakes the milestones pass.
    fn moved(&self, f: &str, note: &str, releases: bool) {
        self.note(f, note);
        if let Some(tab) = self.board.tabs.get(f) {
            tab.sink.input(Input::Moved(note.to_owned()));
            tab.sync.notify_one();
        }
        if releases && let Some(w) = self.milestones_wanted(f) {
            w.notify_one();
        }
        let _ = self.board.changes.send(Change::Queue(f.to_owned()));
    }

    /// What the milestones pass of `f` makes Obeya's board from: the queue
    /// and the open issues as the last sync read them, and when that sync
    /// began. None before a sync has read GitHub.
    pub fn lineup(&self, f: &str) -> Option<workshop_sync::milestones::Lineup> {
        let tab = self.board.tabs.get(f)?;
        let managed = self.managed(f);
        let stored = self.store.order(f).ok()?;
        let s = lock(&tab.synced);
        let view = s.view.clone()?;
        let read_from = s.read_from?;
        let urgent = s
            .open
            .iter()
            .filter(|(n, issue)| rules::urgent_of(issue, &view, **n, managed))
            .map(|(n, _)| *n)
            .collect();
        Some(workshop_sync::milestones::Lineup {
            order: queue::reconcile(&stored, &view),
            skip: &rules::not_placed(&s.open) | &s.epics.left_out,
            unknown: !s.epics.unknown.is_empty(),
            urgent,
            view,
            read_from,
        })
    }

    /// The milestones pass filled `f`'s next release from the backlog: the
    /// millwright's chat hears it as a note, and every Obeya stream of the
    /// factory as a `refill`, which Obeya tells in the chats about the
    /// tickets that moved, and not where none did. The sync reads the releases again.
    pub fn refilled(&self, f: &str, r: workshop_sync::milestones::Refilled) {
        self.note(f, &filled(&r));
        if let Some(tab) = self.board.tabs.get(f) {
            tab.sync.notify_one();
        }
        let _ = self.board.changes.send(Change::Queue(f.to_owned()));
        if !r.tickets.is_empty() {
            let _ = self
                .board
                .changes
                .send(Change::Refill(f.to_owned(), r.release, r.tickets));
        }
    }

    /// The releases, the queue and the board of `f` as last read.
    fn plans(&self, f: &str) -> Result<Plans, Refusal> {
        // Milestones a person keeps by hand have no slots to plan with.
        self.milestone_setup(f)
            .filter(|s| s.mode == settings::Milestones::Industry)
            .ok_or_else(|| refusal(StatusCode::NOT_FOUND, NO_RELEASES))?;
        let read = self
            .milestones
            .get()
            .and_then(|m| lock(&m.read).get(f).cloned());
        let r = match read {
            Some(Ok(v)) => {
                rules::releases_of(&v).ok_or_else(|| refusal(StatusCode::CONFLICT, NOT_MADE))?
            }
            _ => return Err(refusal(StatusCode::CONFLICT, UNREAD_RELEASES)),
        };
        let tab = self
            .board
            .tabs
            .get(f)
            .ok_or_else(|| refusal(StatusCode::NOT_FOUND, NO_RELEASES))?;
        let stored = self
            .store
            .order(f)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let chosen = self
            .store
            .releases(f)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
            .chosen;
        let managed = self.managed(f);
        let s = lock(&tab.synced);
        let view = s
            .view
            .clone()
            .ok_or_else(|| refusal(StatusCode::CONFLICT, UNREAD_QUEUE))?;
        let order = queue::reconcile(&stored, &view);
        let board = rules::board_of(&order, &view, &s.open, managed, &r.slots);
        Ok(Plans {
            r,
            view,
            board,
            chosen,
            left_out: s.left_out.clone(),
            read_at: s.read_at,
        })
    }

    /// `GET .../releases`: current, next and the backlog, in Obeya's words,
    /// and the release presses. What is not read yet is an `error`, never a
    /// guess.
    async fn obeya_releases(&self, by: &By, f: &str) -> Response<Out> {
        let p = match self.plans(f) {
            Ok(p) => p,
            Err((StatusCode::CONFLICT, why)) => {
                return json_answer(StatusCode::OK, &json!({ "error": why }));
            }
            Err((status, why)) => return error(status, &why),
        };
        let order = match self.store.order(f) {
            Ok(o) => queue::reconcile(&o, &p.view),
            Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, &e),
        };
        let mut v = rules::board_json(&p.board, &p.r, &p.view, &order, &p.chosen, &p.left_out);
        v["generatedAt"] = read_of(p.read_at).0;
        v["release"] = match self.offers(f) {
            Ok(o) => match self.offers_json(by, f, &o).await {
                Ok(o) => o,
                Err(busy) => return *busy.said(),
            },
            Err((_, why)) => return error(StatusCode::INTERNAL_SERVER_ERROR, &why),
        };
        json_answer(StatusCode::OK, &v)
    }

    /// The minor and the patch release of `f` as Obeya offers them, from
    /// the pass's last read and the release pending in the store now.
    fn offers(&self, f: &str) -> Result<Offers, Refusal> {
        let setup = self
            .milestone_setup(f)
            .ok_or_else(|| refusal(StatusCode::NOT_FOUND, NO_RELEASES))?;
        let read = self
            .milestones
            .get()
            .and_then(|m| lock(&m.read).get(f).cloned());
        let Some(Ok(view)) = read else {
            return Err(refusal(StatusCode::CONFLICT, UNREAD_RELEASES));
        };
        let kept = self
            .store
            .releases(f)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        Ok(workshop_sync::milestones::offers(
            &view,
            setup.release.as_ref().map(|r| r.roll),
            &kept,
        ))
    }

    /// The offers as JSON, each prepared one with its bump's preview as the
    /// factory reports it, the way a ticket row reads its own.
    async fn offers_json(&self, by: &By, f: &str, o: &Offers) -> Result<Value, Busy> {
        let mut v = json!(o);
        let prepared: Vec<u64> = [&o.minor, &o.patch]
            .iter()
            .filter_map(|k| k.pull.as_ref().map(|p| p.number))
            .collect();
        let status = if prepared.is_empty() {
            None
        } else {
            self.floor_status(by, f).await?.read()
        };
        let previews = super::previews_of(status.as_ref());
        for (key, k) in [("minor", &o.minor), ("patch", &o.patch)] {
            v[key]["uat"] = match &k.pull {
                Some(p) => rules::preview_of(previews.as_deref(), &[p.number]),
                None => Value::Null,
            };
        }
        Ok(v)
    }

    /// The milestones pass of `f` reads the releases again, and every
    /// stream of the factory is told to.
    fn release_pressed<T>(&self, f: &str, done: &Result<T, Refused>) {
        if !workshop_sync::milestones::wants_a_pass(done) {
            return;
        }
        if let Some(w) = self.milestones_wanted(f) {
            w.notify_one();
        }
        let _ = self.board.changes.send(Change::Queue(f.to_owned()));
    }

    /// The kind of release a press names, the sites to make it through, its
    /// offer, and the version the page showed, when the press names it.
    async fn release_press<B>(
        &self,
        f: &str,
        req: Request<B>,
    ) -> Result<(Kind, Option<Sites>, Offer, Option<String>), Box<Response<Out>>>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let asked = object(req).await?;
        let kind = match asked["kind"].as_str() {
            Some("minor") => Kind::Minor,
            Some("patch") => Kind::Patch,
            _ => {
                return Err(refuse(
                    StatusCode::BAD_REQUEST,
                    "The press names no kind of release.",
                ));
            }
        };
        let shown = match asked.get("version") {
            None => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|v| Version::parse(v).is_some_and(|read| read.to_string() == **v))
                    .ok_or_else(|| refuse(StatusCode::BAD_REQUEST, NOT_A_VERSION))?
                    .to_owned(),
            ),
        };
        let gh = self.milestone_sites(f).cloned();
        let offers = self.offers(f).map_err(|(s, why)| refuse(s, &why))?;
        let offer = if kind == Kind::Minor {
            offers.minor
        } else {
            offers.patch
        };
        Ok((kind, gh, offer, shown))
    }

    /// A press that GitHub failed: a sign-in it no longer takes
    /// (`Refused::SignedOut`, read from the outcome) ends the person's
    /// sessions, as the other writes do.
    fn release_failed(
        &self,
        f: &str,
        person: &auth::Person,
        why: &str,
        signed_out: bool,
    ) -> Response<Out> {
        eprintln!("industry-workshop: {f}: release: {why}");
        if signed_out {
            self.refused_by_provider(person);
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        }
        error(
            StatusCode::BAD_GATEWAY,
            "The tracker did not take the press.",
        )
    }

    /// `POST .../releases/prepare {"kind", "version"?}`: the first step of a release,
    /// the Milestones page's own press. It opens the version bump pull
    /// request as the person, and nothing is merged.
    async fn obeya_prepare<B>(
        self: Arc<Self>,
        f: &str,
        person: &auth::Person,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let (kind, gh, offer, shown) = match self.release_press(f, req).await {
            Ok(k) => k,
            Err(r) => return *r,
        };
        if let Some(why) = offer.prepare.why.as_deref().filter(|_| !offer.prepare.can) {
            return error(StatusCode::CONFLICT, why);
        }
        let (Some(setup), Some(gh)) = (self.milestone_setup(f), gh) else {
            return error(StatusCode::SERVICE_UNAVAILABLE, NO_RELEASES);
        };
        let what = if kind == Kind::Minor {
            Press::Release { version: shown }
        } else {
            Press::Patch { version: shown }
        };
        let person = &person.looked_up();
        let key = self.hold_person(person);
        let (app, setup) = (Arc::clone(&self), setup.clone());
        let (name, login) = (f.to_owned(), person.login.clone());
        let done = to_its_end(async move {
            let done = workshop_sync::milestones::press(
                &gh,
                &setup,
                &app.store,
                &login,
                key,
                &what,
                now(),
            )
            .await;
            app.release_pressed(&name, &done);
            done
        })
        .await;
        match done {
            Ok(Pressed {
                pending: Some(p), ..
            }) => json_answer(
                StatusCode::OK,
                &json!({
                    "ok": true,
                    "said": format!("The release of {} is prepared.", p.version),
                    "version": p.version,
                    "pull": { "number": p.pull, "url": p.url },
                }),
            ),
            Ok(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Nothing was prepared."),
            Err(Refused::Conflict(why)) if why == workshop_sync::milestones::MAY_NOT_WRITE => {
                error(StatusCode::CONFLICT, &why)
            }
            Err(Refused::Conflict(why) | Refused::Closed(why)) => {
                eprintln!("industry-workshop: {f}: prepare refused: {why}");
                error(StatusCode::CONFLICT, PREPARE_REFUSED)
            }
            Err(Refused::Outdated(why)) => error(StatusCode::CONFLICT, &why),
            Err(Refused::Failed(why)) => self.release_failed(f, person, &why, false),
            Err(Refused::SignedOut(why)) => self.release_failed(f, person, &why, true),
            Err(Refused::Begun { why, signed_out }) => {
                self.release_failed(f, person, &why, signed_out)
            }
        }
    }

    /// `POST .../releases/release {"kind", "version"?}`: the second step, which merges
    /// the prepared bump as the person. The person presses it, so a person
    /// still merges every release. Read again from GitHub first; the pass
    /// then tags the merge commit.
    async fn obeya_release<B>(
        self: Arc<Self>,
        f: &str,
        person: &auth::Person,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let (kind, gh, offer, shown) = match self.release_press(f, req).await {
            Ok(k) => k,
            Err(r) => return *r,
        };
        // The gate itself is read again from GitHub below; what the pass
        // read last only answers a release that is not prepared.
        if offer.state == Stage::None
            && let Some(why) = offer.release.why.as_deref()
        {
            return error(StatusCode::CONFLICT, why);
        }
        let (Some(setup), Some(gh)) = (self.milestone_setup(f), gh) else {
            return error(StatusCode::SERVICE_UNAVAILABLE, NO_RELEASES);
        };
        let person = &person.looked_up();
        let key = self.hold_person(person);
        let (app, setup, name) = (Arc::clone(&self), setup.clone(), f.to_owned());
        let done = to_its_end(async move {
            let done = workshop_sync::milestones::release_bump(
                &gh,
                &setup,
                &app.store,
                key,
                kind,
                shown.as_deref(),
            )
            .await;
            app.release_pressed(&name, &done);
            done
        })
        .await;
        match done {
            Ok(r) => json_answer(
                StatusCode::OK,
                &json!({
                    "ok": true,
                    "said": format!("The version bump to {} is merged. The release is tagged next.", r.version),
                    "version": r.version,
                    "pull": { "number": r.pull, "url": r.url },
                }),
            ),
            Err(Refused::Conflict(why) | Refused::Outdated(why) | Refused::Closed(why)) => {
                error(StatusCode::CONFLICT, &why)
            }
            Err(Refused::Failed(why)) => self.release_failed(f, person, &why, false),
            Err(Refused::SignedOut(why)) => self.release_failed(f, person, &why, true),
            Err(Refused::Begun { why, signed_out }) => {
                self.release_failed(f, person, &why, signed_out)
            }
        }
    }

    /// `POST .../releases/plan`: what Auto release would move. Nothing is
    /// written.
    fn obeya_plan(&self, f: &str) -> Response<Out> {
        let p = match self.plans(f) {
            Ok(p) => p,
            Err((status, why)) => return error(status, &why),
        };
        let plan = release::auto(&p.board, CAP);
        let (moved, urgent) = plan.counts();
        json_answer(
            StatusCode::OK,
            &json!({ "plan": plan, "moved": moved, "urgent": urgent }),
        )
    }

    /// Whether `person` may write the milestones of a move, asked once before
    /// the first of them, or the answer that refuses the move whole.
    pub(super) async fn may_pull(
        &self,
        f: &str,
        sites: &Sites,
        person: &auth::Person,
    ) -> Result<(), Box<Response<Out>>> {
        let person = &person.looked_up();
        let key = self.hold_person(person);
        let Err(refused) = workshop_sync::milestones::may_pull(sites, &key).await else {
            return Ok(());
        };
        let (why, signed_out) = match refused {
            Refused::Conflict(why) => return Err(refuse(StatusCode::CONFLICT, &why)),
            Refused::Begun { why, signed_out } => (why, signed_out),
            Refused::SignedOut(why) => (why, true),
            Refused::Outdated(why) | Refused::Closed(why) | Refused::Failed(why) => (why, false),
        };
        eprintln!("industry-workshop: {f}: a move between releases: {why}");
        if signed_out {
            self.refused_by_provider(person);
            return Err(refuse(StatusCode::UNAUTHORIZED, "sign in first"));
        }
        Err(refuse(StatusCode::BAD_GATEWAY, &why))
    }

    /// Writes each milestone of `writes` as the person, once they may
    /// ([`App::may_pull`]), and keeps them in the sync's copy and as their
    /// choice, so the board shows them before the next sync reads them back.
    async fn write_releases(
        &self,
        f: &str,
        p: &Plans,
        writes: &[Write],
        person: &auth::Person,
        by: Moves,
    ) -> Result<(), Box<Response<Out>>> {
        let sites = self
            .milestone_sites(f)
            .ok_or_else(|| refuse(StatusCode::SERVICE_UNAVAILABLE, NO_RELEASES))?;
        if !writes.is_empty() {
            self.may_pull(f, sites, person).await?;
        }
        let key = self.hold_person(person);
        let mut done: Vec<(u64, Version, u64)> = Vec::new();
        let mut planned = Vec::new();
        let mut failed = None;
        let mut signed_out = false;
        for w in writes {
            let Some(m) = p.r.milestone(w.to) else {
                failed = Some(format!("The release of #{} is not open.", w.issue));
                break;
            };
            let person = &person.looked_up();
            let key = key.clone();
            // Out of a release by a plan is no person's word on the ticket.
            let out_of = p
                .view
                .releases
                .get(&w.issue)
                .and_then(|v| p.r.milestone(*v));
            let placed = match out_of.filter(|_| by == Moves::Plan && w.to == p.r.slots.backlog) {
                Some(from) => {
                    workshop_sync::milestones::place_planned(sites, key, w.issue, m.number)
                        .await
                        .map(|event| {
                            planned.extend(event.map(|event| (w.issue, from.number, event)));
                        })
                }
                None => workshop_sync::milestones::place(sites, key, w.issue, m.number).await,
            };
            if let Err(r) = placed {
                let why = match r {
                    Refused::SignedOut(why) => {
                        self.refused_by_provider(person);
                        signed_out = true;
                        why
                    }
                    Refused::Conflict(why)
                    | Refused::Outdated(why)
                    | Refused::Closed(why)
                    | Refused::Failed(why)
                    | Refused::Begun { why, .. } => why,
                };
                eprintln!("industry-workshop: {f}: #{}: {why}", w.issue);
                failed = Some(format!("#{} could not be moved: {why}", w.issue));
                break;
            }
            done.push((w.issue, w.to, m.number));
        }
        if let Some(tab) = self.board.tabs.get(f)
            && let Some(view) = lock(&tab.synced).view.as_mut()
        {
            for (issue, to, _) in &done {
                view.releases.insert(*issue, *to);
            }
        }
        let kept = self.store.update_releases(f, |r| {
            for (issue, _, number) in &done {
                r.chosen.insert(*issue, *number);
                r.planned.remove(issue);
                r.stays.remove(issue);
            }
            // Behind the last move: a sync that began before this can lack that one.
            let kept_at = net::now();
            let of = |(issue, out_of, event)| {
                let p = Planned {
                    out_of,
                    event,
                    kept_at,
                };
                (issue, p)
            };
            r.planned.extend(planned.into_iter().map(of));
            Ok(())
        });
        if let Err(e) = kept {
            eprintln!("industry-workshop: {f}: releases chosen: {e}");
        }
        match failed {
            Some(why) => {
                // What was written stays written: every page reads it again.
                if !done.is_empty() {
                    let _ = self.board.changes.send(Change::Queue(f.to_owned()));
                }
                if signed_out {
                    return Err(refuse(StatusCode::UNAUTHORIZED, "sign in first"));
                }
                Err(refuse(StatusCode::BAD_GATEWAY, &why))
            }
            None => Ok(()),
        }
    }

    /// Keeps the work order in the order a plan's board shows: `order`
    /// makes it, [`release::order_after`] for a person's move and
    /// [`release::order_after_auto`] for Auto release. `top` is what a
    /// person moved to the top.
    async fn order_as(
        &self,
        f: &str,
        plan: &Plan,
        order_after: fn(&Order, &Plan) -> Order,
        top: Option<u64>,
    ) -> Result<(), Box<Response<Out>>> {
        let tab = self
            .board
            .tabs
            .get(f)
            .ok_or_else(|| Box::new(not_found()))?;
        let _moves = tab.moves.lock().await;
        let view = match self.synced_view(f) {
            Ok(v) => v,
            Err((status, why)) => return Err(refuse(status, &why)),
        };
        let kept: Order = self
            .store
            .order(f)
            .map(|o| queue::keep(&o, &view))
            .map_err(|e| refuse(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
        let after = order_after(&queue::reconcile(&kept, &view), plan);
        self.store
            .set_order(f, &queue::put_back(&kept, after, &view, top))
            .map_err(|e| refuse(StatusCode::INTERNAL_SERVER_ERROR, &e))
    }

    /// `POST .../releases/apply {"basis"}`: Auto release, written as the
    /// person, only on the board its plan was made from.
    async fn obeya_apply<B>(&self, f: &str, person: &auth::Person, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        if let Err(r) = self.may_move(f, person) {
            return *r;
        }
        let asked = match object(req).await {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let Some(basis) = asked["basis"].as_str() else {
            return error(StatusCode::BAD_REQUEST, "The press names no plan.");
        };
        let Some(tab) = self.board.tabs.get(f) else {
            return not_found();
        };
        let (p, plan) = {
            let _moves = tab.moves.lock().await;
            let p = match self.plans(f) {
                Ok(p) => p,
                Err((status, why)) => return error(status, &why),
            };
            if release::basis(&p.board) != basis {
                return error(StatusCode::CONFLICT, PLAN_STALE);
            }
            let plan = release::auto(&p.board, CAP);
            (p, plan)
        };
        let writes = release::writes(&plan, &p.r.slots);
        if let Err(r) = self
            .write_releases(f, &p, &writes, person, Moves::Plan)
            .await
        {
            return *r;
        }
        if let Err(r) = self
            .order_as(f, &plan, release::order_after_auto, None)
            .await
        {
            return *r;
        }
        let (moved, _) = plan.counts();
        let said = if moved == 0 {
            "Every ticket is in its release already.".to_owned()
        } else {
            format!("{} moved to their releases.", tickets_said(moved))
        };
        let note = format!(
            "{} applied Auto release: {} moved",
            person.login,
            tickets_said(moved)
        );
        self.moved(f, &note, true);
        json_answer(
            StatusCode::OK,
            &json!({ "ok": true, "said": said, "moved": moved }),
        )
    }

    /// `POST .../releases/move {"pin", "to", "at", "basis"}`: a person puts
    /// a ticket, or its epic whole, in a release at a place, work being
    /// planned or built included. Refused, with `basis`, when the board is
    /// no longer the one the person moved on.
    async fn obeya_place<B>(&self, f: &str, person: &auth::Person, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        if let Err(r) = self.may_move(f, person) {
            return *r;
        }
        let asked = match object(req).await {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let (Ok(pin), Ok(to)) = (
            serde_json::from_value::<Pin>(asked["pin"].clone()),
            serde_json::from_value::<Slot>(asked["to"].clone()),
        ) else {
            return error(
                StatusCode::BAD_REQUEST,
                "The press needs a ticket and a release to move it to.",
            );
        };
        let at = match &asked["at"] {
            Value::Null => usize::MAX,
            a => match a.as_u64().and_then(|a| usize::try_from(a).ok()) {
                Some(a) => a,
                None => return error(StatusCode::BAD_REQUEST, "The place is not a number."),
            },
        };
        // The board the person moved on. A place counts on it, so a move
        // that lands after someone else's is refused, not made elsewhere.
        let seen = match &asked["basis"] {
            Value::Null => None,
            Value::String(b) => Some(b.clone()),
            _ => {
                return error(
                    StatusCode::BAD_REQUEST,
                    "The board the move was made on is not named.",
                );
            }
        };
        let Some(tab) = self.board.tabs.get(f) else {
            return not_found();
        };
        let (p, plan, unit) = {
            let _moves = tab.moves.lock().await;
            let p = match self.plans(f) {
                Ok(p) => p,
                Err((status, why)) => return error(status, &why),
            };
            if seen.is_some_and(|b| b != release::basis(&p.board)) {
                return error(StatusCode::CONFLICT, BOARD_STALE);
            }
            if p.r.slots.version(to).is_none() {
                return error(StatusCode::CONFLICT, NO_CURRENT);
            }
            let unit = rules::unit_of(&p.view, &pin);
            let from = p.board.slot_of(&unit);
            let after = match release::place(&p.board, &pin, to, at) {
                Ok(b) => b,
                Err(why) => return error(StatusCode::CONFLICT, &why),
            };
            let moved = after.get(to).iter().find(|u| u.pin == unit).cloned();
            let moves = match (from, moved) {
                (Some(from), Some(u)) if from != to => vec![Moved {
                    pin: unit.clone(),
                    from,
                    to,
                    tickets: u.tickets.len(),
                    urgent: u.urgent(),
                }],
                _ => Vec::new(),
            };
            let plan = Plan {
                basis: release::basis(&p.board),
                board: after,
                moves,
            };
            (p, plan, unit)
        };
        let writes = release::writes(&plan, &p.r.slots);
        if let Err(r) = self
            .write_releases(f, &p, &writes, person, Moves::Person)
            .await
        {
            return *r;
        }
        let (Pin::Issue(top) | Pin::Epic(top)) = unit;
        let top = (at == 0).then_some(top);
        if let Err(r) = self.order_as(f, &plan, release::order_after, top).await {
            return *r;
        }
        let n = match pin {
            Pin::Issue(n) | Pin::Epic(n) => n,
        };
        let title = p.r.shown.get(&to).map(|m| m.title.clone());
        let said = match (&unit, &title) {
            (Pin::Epic(e), Some(t)) if *e != n => {
                format!(
                    "#{n} and its epic #{e} are in {}, {t}.",
                    rules::slot_words(to)
                )
            }
            (_, Some(t)) => format!("#{n} is in {}, {t}.", rules::slot_words(to)),
            (_, None) => format!("#{n} is in {}.", rules::slot_words(to)),
        };
        let note = format!("{} moved #{n} to {}", person.login, rules::slot_words(to));
        self.moved(f, &note, true);
        json_answer(StatusCode::OK, &json!({ "ok": true, "said": said }))
    }

    /// The person acts' checks of the person, with Obeya's access.
    pub(super) async fn obeya_triage(&self, person: &auth::Person, f: &str) -> Option<bool> {
        let o = self.obeya.get()?;
        let repos = lock(&self.board.known).repos.clone();
        let env = ticket_acts::Env {
            kept: &self.obeya_kept,
            store: &self.store,
            board: &self.board,
            repos: &repos,
            sites: self.tickets.get().map(|t| &t.sites),
            access: o,
            now: now(),
        };
        let person = &person.looked_up();
        let got = ticket_acts::triage(&env, person, f).await;
        if got.as_ref().is_err_and(|r| r.signed_out) {
            self.refused_by_provider(person);
        }
        got.ok().flatten()
    }

    /// `GET .../ticket/<n>`: the ticket page's view for the person, with the
    /// state's kind, the whole text, Withdraw and "Change it" always, what
    /// the millwright asks and did on it, and its pull request's preview.
    async fn obeya_ticket(&self, f: &str, n: &str, person: &auth::Person) -> Response<Out> {
        self.obeya_ticket_saying(f, n, person, None).await
    }

    /// The ticket's view after a press that is done. A 503 would say that it is
    /// not, so without a place to read the factory the answer is a 502.
    async fn obeya_ticket_after(
        &self,
        f: &str,
        n: &str,
        person: &auth::Person,
        said: Option<String>,
    ) -> Response<Out> {
        let r = self.obeya_ticket_saying(f, n, person, said).await;
        if r.status() == StatusCode::SERVICE_UNAVAILABLE {
            return error(StatusCode::BAD_GATEWAY, super::DONE_UNSEEN);
        }
        r
    }

    /// The ticket's view, with `said` when a press has words of its own for
    /// the answer.
    async fn obeya_ticket_saying(
        &self,
        f: &str,
        n: &str,
        person: &auth::Person,
        said: Option<String>,
    ) -> Response<Out> {
        let (t, setup, n) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let by = By::annex(Some(person.counted_as()));
        let (view, triage) = tokio::join!(
            self.ticket_view(t, setup, n, (whose(person), &by), Age::Any),
            self.obeya_triage(person, f),
        );
        let super::TicketView {
            json: mut v,
            issue,
            now_is,
            status,
            history,
            ..
        } = match view {
            Ok(x) => x,
            Err(r) => return *r,
        };
        // The question's id is for the Interface's pages, whose presses name
        // it.
        for asked in ["question", "stop"] {
            if let Some(asked) = v[asked].as_object_mut() {
                asked.remove("id");
            }
        }
        let free = v["lock"].is_null();
        let (withdraw, change) = triage.map_or((false, false), |triage| {
            ticket_acts::walk_back(&issue, &now_is, person, triage)
        });
        v["walk"] = json!({ "may_withdraw": withdraw && free, "may_change": change && free });
        let shown = rules::state(&now_is);
        v["state"]["kind"] = json!(shown.kind);
        if let Some(p) = shown.phase {
            v["state"]["phase"] = json!(p);
        }
        v["text"] = json!(issue_text(&issue));
        let writers = self
            .writers(
                &setup.repo,
                &rules::item_ask_candidates(&issue, n, &setup.machine),
            )
            .await;
        let open = rules::item_open_ask(&issue, n, &setup.machine, &writers);
        let answers = match open {
            Some(_) => self.would_answer(&setup.repo, &person.login).await,
            None => false,
        };
        let mut ask = json!(open);
        if ask.is_object() {
            ask["answers"] = json!(answers);
        }
        v["millwright"] = json!({
            "ask": ask,
            "acts": rules::item_millwright_acts(&issue, n),
        });
        v["preview"] = preview_for(&issue, status.as_ref(), history.as_deref());
        if let Some(actions) = v["actions"].as_array_mut()
            && setup.managed()
        {
            actions.push(self.close_press(f, n, &issue, &now_is));
        }
        if let Some(said) = said {
            v["said"] = json!(said);
        }
        json_answer(StatusCode::OK, &v)
    }

    /// The close press of ticket `n`'s view, greyed out with the rule's
    /// sentence when it may not be closed now, and the reasons it offers.
    fn close_press(
        &self,
        f: &str,
        n: u64,
        issue: &WorkItem,
        now_is: &queue::ticket::Ticket,
    ) -> Value {
        let why = match self.closing_of(f, n, issue, true) {
            None => Some(UNREAD_QUEUE.to_owned()),
            // Any reason the rule takes without another ticket: the page
            // asks for the reason and the ticket a duplicate names.
            Some(c) => {
                queue::ticket::close(now_is, &c, queue::ticket::Reason::Completed, None, None, "")
                    .err()
            }
        };
        let reasons = queue::ticket::Reason::ALL.map(queue::ticket::Reason::word);
        json!({
            "kind": "close",
            "text": "Close",
            "enabled": why.is_none(),
            "why": why,
            "reasons": reasons,
        })
    }

    /// `GET .../ticket/<n>/entry/<id>`: one logbook entry, its text whole.
    async fn obeya_entry(&self, f: &str, n: &str, id: &str) -> Response<Out> {
        let (t, setup, n) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        match self.read_issue(t, setup, n, Age::Recent).await {
            Ok(Some(issue)) => match ticket_chat::entry(&issue, id) {
                Some(e) => json_answer(StatusCode::OK, &e),
                None => error(StatusCode::NOT_FOUND, "There is no such entry."),
            },
            Ok(None) => not_found(),
            Err(e) => error(StatusCode::BAD_GATEWAY, &e),
        }
    }

    /// `GET .../ticket/<n>/session?offset=<bytes>`: a chunk of the console
    /// of the cycle the factory is on for open ticket `n`, else of the
    /// ticket's last run, cleaned for a page (`crate::console`).
    /// Without an offset it is the end of the console; with one, what
    /// follows it. `{"run": null}` when the ticket has no run with a
    /// console. Which run is the last one is `factory_read::TicketRuns`'s
    /// word: where that is not known the person is told so, and what else is
    /// in doubt the first look says before the text. A look with an offset
    /// has no place for it: a run at work that is in doubt is followed no
    /// further, so that nobody reads "live" on an old word.
    async fn obeya_session(&self, f: &str, n: &str, query: Option<&str>) -> Response<Out> {
        use crate::console;
        let (t, setup, n) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let offset = match query.and_then(|q| param(q, "offset")) {
            None => None,
            Some(o) => match o.parse::<u64>() {
                Ok(o) => Some(o),
                Err(_) => {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "The offset is not a number of bytes.",
                    );
                }
            },
        };
        match self.read_issue(t, setup, n, Age::Recent).await {
            Ok(Some(issue)) if ticket_chat::is_open(&issue) => {}
            Ok(_) => return error(StatusCode::NOT_FOUND, NO_OPEN_TICKET),
            Err(e) => return error(StatusCode::BAD_GATEWAY, &e),
        }
        let Some(c) = self.consoles.get().and_then(|c| c.get(f)) else {
            return error(StatusCode::SERVICE_UNAVAILABLE, UNREAD_CONSOLE);
        };
        let read = async {
            let (run, doubts) = match c.runs(n).await?.last() {
                Ok(Some(last)) => last,
                Ok(None) => return Ok(Ok(json!({ "run": null }))),
                Err(why @ ReadError::NotKnown(_)) => return Ok(Err(why.to_string())),
                Err(e) => return Err(e.to_string()),
            };
            let (logs, left_out) = match run.logs.clone() {
                Some(l) => (l, None),
                None => {
                    let full = c.session(&run.id).await?;
                    (full.logs, full.logs_left_out)
                }
            };
            if !console::has_log(&logs, console::LOG) {
                if left_out.is_some_and(|n| n > 0) {
                    return Ok(Err(console::LEFT_OUT.to_owned()));
                }
                // That there is no console is not said where a newer run may have one.
                let doubt = doubts.into_iter().next();
                let unsure = |doubt| ReadError::NotKnown(doubt).to_string();
                return Ok(doubt.map_or(Ok(json!({ "run": null })), |d| Err(unsure(d))));
            }
            if offset.is_some()
                && run.live
                && let Some(doubt) = doubts.first()
            {
                return Ok(Err(doubt.to_string()));
            }
            let before = offset.map_or_else(|| console::before(&doubts), |_| String::new());
            let most = console::CHUNK - before.len();
            let got = console::chunk(c.as_ref(), &run.id, offset, most).await?;
            let more = run.live || got.more;
            let s = console::shown(most, &got.text, got.start, more, offset.is_none());
            Ok::<_, String>(Ok(json!({
                "run": run.id,
                "live": run.live,
                "offset": s.offset,
                "next": s.next,
                "size": got.size,
                "text": format!("{before}{}", s.text),
            })))
        };
        match tokio::time::timeout(CONSOLE_WAIT, read).await {
            Ok(Ok(Ok(v))) => json_answer(StatusCode::OK, &v),
            Ok(Ok(Err(why))) => error(
                StatusCode::BAD_GATEWAY,
                &format!("{UNREAD_CONSOLE} It is not shown because {why}."),
            ),
            Ok(Err(e)) => {
                eprintln!("industry-workshop: {f} #{n}: the session console: {e}");
                error(StatusCode::BAD_GATEWAY, UNREAD_CONSOLE)
            }
            Err(_) => error(StatusCode::GATEWAY_TIMEOUT, UNREAD_CONSOLE),
        }
    }

    /// `POST .../ticket/<n>/act`: a press, checked and written exactly as the
    /// ticket page's. A comment has its own route, with the ask's guard.
    async fn obeya_act<B>(
        &self,
        f: &str,
        n: &str,
        person: &auth::Person,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let asked = match object(req).await {
            Ok(v) => v,
            Err(r) => return *r,
        };
        if asked["kind"] == "log" {
            return error(
                StatusCode::BAD_REQUEST,
                "A comment is posted with its own press.",
            );
        }
        if asked["kind"] == "refine" {
            return error(StatusCode::BAD_REQUEST, ticket_chat::REFINE_REMOVED);
        }
        if asked.get("by").is_some() {
            return match serde_json::from_value::<ticket_chat::AnswerBody>(asked) {
                Ok(body) => self.obeya_answer(f, n, person, &body).await,
                Err(_) => error(StatusCode::BAD_REQUEST, "the body is not a press"),
            };
        }
        // An answer is the press with `by`, above: `{"kind": "answer"}`
        // alone names no word and is no press.
        let action = match serde_json::from_value::<queue::ticket::Action>(asked.clone()) {
            Ok(queue::ticket::Action::Log { .. } | queue::ticket::Action::Answer { .. })
            | Err(_) => {
                return error(StatusCode::BAD_REQUEST, "the body is not a press");
            }
            Ok(a) => a,
        };
        let (t, setup, number) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        // "To the top" moves the work order too, which needs a sync first;
        // said here in Obeya's words, before anything is read.
        let unread = self
            .board
            .tabs
            .get(f)
            .is_none_or(|tab| lock(&tab.synced).view.is_none());
        if action == queue::ticket::Action::Top && unread {
            return error(StatusCode::CONFLICT, UNREAD_QUEUE);
        }
        let by = Presser::of(person);
        let _place = match place_of(t, f, number, What { by, asked }) {
            Ok(p) => p,
            Err(r) => return *r,
        };
        if let queue::ticket::Action::Close { .. } = action {
            let said = match self.close_on(t, setup, number, person, &action).await {
                Ok((_, said)) => said,
                Err(r) => return *r,
            };
            return self.obeya_ticket_after(f, n, person, Some(said)).await;
        }
        if let Err(r) = self
            .press_on(t, setup, number, person, &action, None, |_| Ok(()))
            .await
        {
            return *r;
        }
        let said = matches!(action, queue::ticket::Action::Reply { .. })
            .then(|| ticket_chat::REPLY_SAID.to_owned());
        self.obeya_ticket_after(f, n, person, said).await
    }

    /// The answer action of `POST .../ticket/<n>/act` from industry 2.0:
    /// `{"issue", "choice", "text"?, "by"}` (tehas-obeya#61), sent to the
    /// factory's `tehas answer` ([`App::answer_routed`]).
    async fn obeya_answer(
        &self,
        f: &str,
        n: &str,
        person: &auth::Person,
        body: &ticket_chat::AnswerBody,
    ) -> Response<Out> {
        let (t, setup, number) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let ask = match ticket_chat::answer_press(body, number) {
            Ok(ask) => ask,
            Err(why) => return error(StatusCode::BAD_REQUEST, why),
        };
        let by = By::annex(Some(person.counted_as()));
        if let Err(r) = self
            .answer_routed(t, setup, number, (person, &by), &ask, None)
            .await
        {
            return *r;
        }
        let said = Some(ticket_chat::ANSWER_SAID.to_owned());
        self.obeya_ticket_after(f, n, person, said).await
    }

    /// `POST .../ticket/<n>/comment {"text", "answers_ask", "key"?}`: the
    /// person's words, posted as theirs on the ticket. Where the millwright
    /// waits on an answer, a comment would be taken as it, so it is posted
    /// only when the request says it answers; otherwise the answer is 409
    /// with the ask, so Obeya can offer its choices. With a `key`, Obeya's
    /// own id for the press: a repeat of the same person, ticket and key
    /// answers the first press's url and posts nothing more, a repeat of a
    /// press with no end yet posts nothing while the claim is fresh and
    /// answers 409, and a claim past the pending window presses again. A
    /// press that wrote nothing leaves its key free ([`App::end_key`]). A
    /// comment without a key presses every time, as before.
    async fn obeya_comment<B>(
        &self,
        f: &str,
        n: &str,
        person: &auth::Person,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let asked = match object(req).await {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let Some(text) = asked["text"].as_str().map(str::trim) else {
            return error(StatusCode::BAD_REQUEST, "The press holds no comment.");
        };
        if text.is_empty() {
            return error(StatusCode::BAD_REQUEST, "There is nothing to post.");
        }
        if text.chars().count() > LOG_MAX {
            return error(StatusCode::BAD_REQUEST, "That is too long for one comment.");
        }
        let key = match asked.get("key") {
            None | Some(Value::Null) => None,
            Some(Value::String(k)) => {
                let k = k.trim();
                if k.is_empty() {
                    return error(StatusCode::BAD_REQUEST, "The comment key is empty.");
                }
                if k.len() > COMMENT_KEY_MAX {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "That is too long for one comment key.",
                    );
                }
                Some(k.to_owned())
            }
            Some(_) => {
                return error(StatusCode::BAD_REQUEST, "The comment key is not a word.");
            }
        };
        let answers = asked["answers_ask"] == json!(true);
        let (t, setup, number) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let action = queue::ticket::Action::Log {
            text: text.to_owned(),
        };
        // Whose comment answers the ask is read first, from the issue as it
        // is now; one who commented since counts as not answering. The
        // person's own comment would count only if they may write; one who
        // may not posts an ordinary comment, which the millwright passes over.
        let (writers, counts, issue) = match self.read_issue(t, setup, number, Age::Now).await {
            Ok(Some(issue)) => {
                let writers = self
                    .writers(
                        &setup.repo,
                        &rules::item_ask_candidates(&issue, number, &setup.machine),
                    )
                    .await;
                let counts = match rules::item_open_ask(&issue, number, &setup.machine, &writers) {
                    Some(_) => self.would_answer(&setup.repo, &person.login).await,
                    None => false,
                };
                (writers, counts, issue)
            }
            Ok(None) => return not_found(),
            Err(e) => return error(StatusCode::BAD_GATEWAY, &e),
        };
        // The cut the press was let through on, where the key route read
        // it: the press below acts on this read rather than making a
        // second one of the same cut. None lets the press read it itself,
        // as the pages' press does.
        let mut gate_cut: Option<Option<ticket_chat::Cut>> = None;
        let mut claim = None;
        if let Some(key) = &key {
            let login = person.login.as_str();
            // The row is asked first, as a peek that writes nothing: a
            // key that already posted answers its own address before any
            // guard or wall, whatever the ticket state or the sign-in has
            // since become, as the contract says. A row with no url yet
            // answers nothing here.
            match self
                .store
                .claim(f, number, super::whose(person), key, now(), true)
            {
                Ok(CommentKey::Posted(url)) => {
                    return json_answer(StatusCode::OK, &json!({ "url": url }));
                }
                Ok(_) => {}
                Err(e) => return *refuse(StatusCode::INTERNAL_SERVER_ERROR, &e),
            }
            // The ask's guard, asked of the issue as read now and before
            // any claim: a comment refused here leaves no key behind.
            if counts
                && !answers
                && let Some(ask) = rules::item_open_ask(&issue, number, &setup.machine, &writers)
            {
                return problem(StatusCode::CONFLICT, ASK_WAITS, &json!({ "ask": ask }));
            }
            // The press's own walls, asked before any claim like the
            // ask's guard above: a press they refuse leaves no key behind.
            if let Err(r) = self.press_local_refusal(f, setup, number, person, &action) {
                return *r;
            }
            // The cut is read once: a press GitHub took part of finishes
            // its own ending and the state is not asked of it, and the
            // Pending answer below is decided by this same cut. The press
            // below acts on this read, never a second one.
            let cut = match self.cut_of(f, number, super::whose(person), &action) {
                Ok(c) => c,
                Err(r) => return *r,
            };
            gate_cut = Some(cut.clone());
            if cut.is_none()
                && let Err(r) = self.state_refusal(f, number, setup, &issue, &action, login)
            {
                return *r;
            }
            // A claim can wait for the write lock, so it runs on a
            // blocking thread of its own, with owned copies of its
            // arguments: a waiting claim holds no async task with it.
            // A thread that ends in a panic answers as a store error.
            let store = Arc::clone(&self.store);
            let factory = f.to_owned();
            let commenter = person.clone();
            let comment_key = key.clone();
            let at = now();
            let claimed = tokio::task::spawn_blocking(move || {
                store.claim(
                    &factory,
                    number,
                    super::whose(&commenter),
                    &comment_key,
                    at,
                    false,
                )
            })
            .await
            .unwrap_or_else(|e| Err(format!("store: the comment key: {e}")));
            match claimed {
                // The comment was posted: its own address answers, and
                // GitHub is not pressed again.
                Ok(CommentKey::Posted(url)) => {
                    return json_answer(StatusCode::OK, &json!({ "url": url }));
                }
                // A press of this key ended without a url: only the press
                // GitHub took part of may be finished, never a comment
                // posted twice.
                Ok(CommentKey::Pending) if cut.is_none() => {
                    return *refuse(StatusCode::CONFLICT, KEY_ON_WAY);
                }
                Ok(found) => claim = Some(logbook::Claim::of(key, &found, cut.is_some())),
                Err(e) => return *refuse(StatusCode::INTERNAL_SERVER_ERROR, &e),
            }
        }
        let guard = |issue: &WorkItem| match rules::item_open_ask(
            issue,
            number,
            &setup.machine,
            &writers,
        ) {
            Some(ask) if counts && !answers => Err(Box::new(problem(
                StatusCode::CONFLICT,
                ASK_WAITS,
                &json!({ "ask": ask }),
            ))),
            _ => Ok(()),
        };
        let done = self
            .press_on(t, setup, number, person, &action, gate_cut, guard)
            .await;
        if let Err(r) = self.end_key(f, number, person, claim.as_ref(), &action, &done) {
            return *r;
        }
        match done {
            Ok(url) => json_answer(StatusCode::OK, &json!({ "url": url })),
            Err(r) => *r,
        }
    }

    /// `POST .../ticket/<n>/withdraw {"reason"}` and `.../change {"title",
    /// "body"}`: the person acts' withdraw and change, with their checks and
    /// Obeya's access, written with the person's token. The text of a
    /// change is the one the person pressed to save in their own chat. A
    /// change is refused while the ticket or its epic is being planned or
    /// built, as "Add to the ticket" is: its text is kept (A13). The answer
    /// is the person acts': `{"number","closed"}` or `{"number","changed"}`.
    async fn obeya_walk<B>(
        &self,
        f: &str,
        n: &str,
        which: ticket_acts::Walk,
        person: &auth::Person,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let asked = match object(req).await {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let (t, setup, number) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        // A title or body change is a text change, as adding a point is,
        // and the text is kept while the work is planned or built (A13).
        if which == ticket_acts::Walk::Change
            && let Err(r) = self.unfrozen(f, number)
        {
            return *r;
        }
        let Some(o) = self.obeya.get() else {
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        };
        // Only the fields of the press, so nothing else of the body reaches
        // the person acts.
        let asked = if which == ticket_acts::Walk::Withdraw {
            json!({ "reason": asked["reason"] })
        } else {
            json!({ "title": asked["title"], "body": asked["body"] })
        };
        // A change is held to the text it was made from, so two are no harm.
        let _place = match which {
            ticket_acts::Walk::Withdraw => {
                let (by, asked) = (Presser::of(person), asked.clone());
                match place_of(t, f, number, What { by, asked }) {
                    Ok(p) => Some(p),
                    Err(r) => return *r,
                }
            }
            ticket_acts::Walk::Change => None,
        };
        let walk = super::Walk {
            access: o,
            kept: &self.obeya_kept,
        };
        match self
            .walk(&walk, t, setup, number, which, asked, person)
            .await
        {
            Ok(v) => json_answer(StatusCode::OK, &v),
            Err(r) => *r,
        }
    }

    /// The synced queue view of `f`, or a 409 with [`UNREAD_QUEUE`] when
    /// there is none.
    fn synced_view(&self, f: &str) -> Result<View, Refusal> {
        self.board
            .tabs
            .get(f)
            .and_then(|tab| lock(&tab.synced).view.clone())
            .ok_or_else(|| refusal(StatusCode::CONFLICT, UNREAD_QUEUE))
    }

    /// Refused while ticket `number` of `f`, or an epic it belongs to with
    /// a part underway, is being planned or built, since its text is kept
    /// (A13), and before the first sync, since that cannot be told. Read
    /// from the synced queue view.
    fn unfrozen(&self, f: &str, number: u64) -> Result<(), Box<Response<Out>>> {
        let view = self
            .synced_view(f)
            .map_err(|(status, why)| refuse(status, &why))?;
        match rules::text_frozen(&view, number) {
            Some(why) => Err(refuse(StatusCode::CONFLICT, &why)),
            None => Ok(()),
        }
    }

    /// `POST .../ticket/<n>/text {"append"}`: "Add to the ticket", a point
    /// agreed in the person's chat added to the ticket's text under its
    /// heading, as the person, so a later blueprint reads it. Refused while
    /// the ticket or its epic is being planned or built, since its text is
    /// kept (A13), and before the first sync, since that cannot be told.
    /// A point that holds what looks like a secret is refused (422), as a
    /// filing is. The answer is `{"ok": true, "url"}`.
    async fn obeya_text<B>(
        &self,
        f: &str,
        n: &str,
        person: &auth::Person,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let asked = match object(req).await {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let Some(raw) = asked["append"].as_str() else {
            return error(StatusCode::BAD_REQUEST, "The press holds nothing to add.");
        };
        let point = match rules::point_of(raw) {
            Ok(p) => p,
            Err(why) => return error(StatusCode::BAD_REQUEST, why),
        };
        // Checked before anything is asked, as each ticket of a filing is.
        if let Some(r) = ticket_acts::point_refused(raw, &point) {
            return replied(r.status, StatusCode::INTERNAL_SERVER_ERROR, &r.body);
        }
        let (t, setup, number) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        if let Err(r) = self.unfrozen(f, number) {
            return *r;
        }
        let Some(o) = self.obeya.get() else {
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        };
        let repos = lock(&self.board.known).repos.clone();
        let env = ticket_acts::Env {
            kept: &self.obeya_kept,
            store: &self.store,
            board: &self.board,
            repos: &repos,
            sites: self.tickets.get().map(|t| &t.sites),
            access: o,
            now: now(),
        };
        let person = &person.looked_up();
        let r = ticket_acts::append(&env, &setup.factory, number, &point, person).await;
        if r.status != 200 {
            if r.signed_out {
                self.refused_by_provider(person);
            }
            return replied(r.status, StatusCode::INTERNAL_SERVER_ERROR, &r.body);
        }
        // The tracker changed: the ticket and every stream of it read it
        // afresh.
        let _ = self.read_issue(t, setup, number, Age::Now).await;
        let _ = self
            .board
            .changes
            .send(Change::Ticket(setup.factory.clone(), number));
        json_answer(StatusCode::OK, &r.body)
    }

    /// `GET .../activity?issue=<n>`: what the millwright logged it did on
    /// ticket `n`, newest first, from the last read of its memory. That read
    /// keeps each factory's latest actions (`workshop_sync::LATEST`), so an older
    /// one is not here. Not read yet: 503, never an empty list.
    fn obeya_activity(&self, f: &str, query: Option<&str>) -> Response<Out> {
        let issue = query
            .and_then(|q| param(q, "issue"))
            .and_then(|n| n.parse::<u64>().ok())
            .filter(|n| (1..=factory_api::ISSUE_MAX).contains(n));
        let Some(issue) = issue else {
            return error(StatusCode::BAD_REQUEST, "The ticket is not a number.");
        };
        let kept = lock(&self.board.activity);
        let Some((acts, _)) = &kept.last else {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "The millwright's actions have not been read yet.",
            );
        };
        let mut mine: Vec<&workshop_sync::Act> = acts
            .iter()
            .filter(|a| a.factory == f && a.issue == issue && workshop_sync::is_action(a))
            .collect();
        mine.sort_by_key(|a| std::cmp::Reverse((a.at, a.seq)));
        let rows: Vec<Value> = mine
            .into_iter()
            .map(|a| json!({ "at": a.at, "issue": a.issue, "verb": a.verb, "detail": a.detail }))
            .collect();
        json_answer(StatusCode::OK, &json!(rows))
    }

    /// Where a new ticket goes: the release of `epic`, else the backlog. Its
    /// version, milestone number and title, and its slot when it is one.
    fn file_target(
        &self,
        f: &str,
        epic: Option<u64>,
    ) -> Result<(u64, String, Option<Slot>), Refusal> {
        let read = self
            .milestones
            .get()
            .filter(|m| {
                m.setups
                    .get(f)
                    .is_some_and(|s| s.mode == settings::Milestones::Industry)
            })
            .ok_or_else(|| refusal(StatusCode::CONFLICT, NO_RELEASES))?;
        let r = match lock(&read.read).get(f) {
            Some(Ok(v)) => {
                rules::releases_of(v).ok_or_else(|| refusal(StatusCode::CONFLICT, NOT_MADE))
            }
            _ => Err(refusal(StatusCode::CONFLICT, UNREAD_RELEASES)),
        }?;
        let version = match epic {
            None => r.slots.backlog,
            Some(e) => {
                let tab = self
                    .board
                    .tabs
                    .get(f)
                    .ok_or_else(|| refusal(StatusCode::NOT_FOUND, NO_RELEASES))?;
                let s = lock(&tab.synced);
                let view = s
                    .view
                    .as_ref()
                    .ok_or_else(|| refusal(StatusCode::CONFLICT, UNREAD_QUEUE))?;
                if !view.epics.contains_key(&e) {
                    return Err((StatusCode::CONFLICT, format!("#{e} is not an open epic.")));
                }
                view.epic_release(e).unwrap_or(r.slots.backlog)
            }
        };
        let m = r
            .milestone(version)
            .ok_or_else(|| refusal(StatusCode::CONFLICT, "The epic's release is not open."))?;
        Ok((m.number, m.title.clone(), r.slots.slot_of(version)))
    }

    /// A write to the tracker as the person that came to `o`: a sign-in it
    /// no longer takes ends ([`App::refused_by_provider`]) and they are asked to
    /// sign in again; anything else is `lost`, said in our words in the log.
    fn refused_write(&self, person: &auth::Person, o: &Outcome, lost: &str) -> Box<Response<Out>> {
        if *o == Outcome::SignedOut {
            self.refused_by_provider(person);
            return refuse(StatusCode::UNAUTHORIZED, "sign in first");
        }
        eprintln!(
            "industry-workshop: {lost} {}",
            workshop_sync::open_work::outcome_clause(o, Speaker::Operator)
        );
        refuse(StatusCode::BAD_GATEWAY, lost)
    }

    /// One write to factory `f`'s tracker as the person, through its site.
    async fn write_as(
        &self,
        f: &str,
        person: &auth::Person,
        write: impl FnOnce(&mut dyn tehas_ports::TicketWrites) -> tehas_ports::Did + Send + 'static,
    ) -> tehas_ports::Did {
        let site = self
            .tickets
            .get()
            .and_then(|t| t.sites.get(f))
            .cloned()
            .ok_or(Outcome::NotFound)?;
        let key = self.hold_person(person);
        pass::blocking(&site, callers::WORKSHOP_PERSON, move |h| {
            let mut w = h.ticket_writes(&tehas_ports::Actor::Person(key))?;
            write(w.as_mut())
        })
        .await
    }

    /// Makes issue `child` a part of `parent`, as the person. One made a
    /// part by an earlier press of the same filing is done; one that is a
    /// part of another parent is refused, never moved.
    async fn link_sub(
        &self,
        f: &str,
        person: &auth::Person,
        parent: u64,
        child: u64,
    ) -> Result<(), Box<Response<Out>>> {
        let lost = format!("#{child} was filed, but could not be made a part of #{parent}.");
        let (Some(p), Some(c)) = (ticket_chat::key(parent), ticket_chat::key(child)) else {
            return Err(refuse(StatusCode::BAD_GATEWAY, &lost));
        };
        let person = &person.looked_up();
        self.write_as(f, person, move |w| w.add_part(&p, &c))
            .await
            .map_err(|o| self.refused_write(person, &o, &lost))
    }

    /// Marks the ticket `n`, filed as a problem, with the project's `bug`
    /// mark, the label 1.x put on, so it counts as urgent as every problem
    /// does. A mark that is on it already is done.
    ///
    /// The mark goes on as the App, not the person: the adapter host lets
    /// no person set a mark. So the workshop asks here what GitHub asked of
    /// the person's own write: only for one who may triage the project does
    /// the App mark, and a standing that cannot be read is none.
    ///
    /// Only this one fixed mark goes on this way, and only on the ticket of
    /// the person's own draft. That is mostly the one this request filed,
    /// but a draft sent again names the ticket it made before, so the mark
    /// goes on that one again, even where someone took it off meanwhile.
    ///
    /// It says whether the mark is on. The write's failure never ends the
    /// person's sign-in, since it is the App's: why is said in the log, and the
    /// filing answers it. A mark that goes on is said there too, with the
    /// person it was set for, whom GitHub does not name.
    async fn mark_problem(&self, f: &str, person: &auth::Person, n: u64) -> bool {
        let lost = |why: &str| {
            eprintln!(
                "industry-workshop: {f}: #{n} was filed, but could not be marked as a problem. {why}"
            );
            false
        };
        let login = &person.login;
        if self.obeya_triage(person, f).await != Some(true) {
            return lost(&format!(
                "{login} may not triage {f}, or it could not be read"
            ));
        }
        let (Some(key), Ok(bug)) = (ticket_chat::key(n), tehas_ports::MarkName::new(PROBLEM))
        else {
            return lost("it has no key, or the mark no name");
        };
        let Some(site) = self.tickets.get().and_then(|t| t.sites.get(f)).cloned() else {
            return lost("no site takes the mark here");
        };
        let mark = tehas_ports::Mark::Project(bug);
        let did = pass::blocking(&site, callers::WORKSHOP_SYNC, move |h| {
            let mut w = h.ticket_writes(&workshop_sync::open_work::QUEUE_ACTOR)?;
            w.mark(&key, &mark)
        })
        .await;
        if let Err(o) = did {
            return lost(&workshop_sync::open_work::outcome_clause(
                &o,
                Speaker::Operator,
            ));
        }
        eprintln!("industry-workshop: {f}: the adapter's app marked #{n} as a problem for {login}");
        true
    }

    /// What follows once the tickets `numbers` of a filing are made: the
    /// parts linked, a problem marked, and each put in the release `to`, a
    /// milestone's number and title on `Sites`. `Err` is the filing's refusal.
    ///
    /// The mark is the App's and the release the person's, so either can
    /// fail alone, and for a person below triage both do: a mark that fails
    /// keeps no ticket out of its release, and one answer says all that was
    /// lost.
    ///
    /// Of `found`, the tickets an earlier press made, one that is in a release
    /// by now is left there and is hung nowhere: this press may finish a cut
    /// filing, and moves nothing. The answer says where such a ticket stays.
    async fn settle_filed(
        &self,
        f: &str,
        person: &auth::Person,
        filing: &rules::Filing,
        (numbers, found): (&[u64], &[u64]),
        to: (&Sites, u64, &str),
    ) -> Result<(), Box<Response<Out>>> {
        let placed = self.placed_already(f, found).await?;
        let is_placed = |n: u64| placed.iter().any(|(p, ..)| *p == n);
        let links = rules::sub_links(filing.epic, rules::joins_epic(filing), numbers);
        for &(up, down) in links.iter().filter(|(_, down)| !is_placed(*down)) {
            self.link_sub(f, person, up, down).await?;
        }
        // A problem is one ticket, never split, so it is the only one filed.
        let marked = !filing.problem || self.mark_problem(f, person, numbers[0]).await;
        let (sites, milestone, title) = to;
        let key = self.hold_person(person);
        for n in numbers.iter().filter(|n| !is_placed(**n)) {
            let person = &person.looked_up();
            match workshop_sync::milestones::place(sites, key.clone(), *n, milestone).await {
                Ok(()) => {}
                Err(Refused::SignedOut(why)) => {
                    eprintln!("industry-workshop: {f}: #{n}: {why}");
                    self.refused_by_provider(person);
                    return Err(refuse(StatusCode::UNAUTHORIZED, "sign in first"));
                }
                Err(
                    Refused::Conflict(why)
                    | Refused::Outdated(why)
                    | Refused::Closed(why)
                    | Refused::Failed(why)
                    | Refused::Begun { why, .. },
                ) => {
                    eprintln!("industry-workshop: {f}: #{n}: {why}");
                    let mark = match marked {
                        true => "",
                        false => "marked as a problem, and could not be ",
                    };
                    return Err(refuse(
                        StatusCode::BAD_GATEWAY,
                        &format!("#{n} was filed, but could not be {mark}put in {title}."),
                    ));
                }
            }
        }
        if !marked {
            let n = numbers[0];
            return Err(refuse(
                StatusCode::BAD_GATEWAY,
                &format!("#{n} was filed, but could not be marked as a problem."),
            ));
        }
        for (n, now, parent) in &placed {
            let up = links.iter().find(|(_, down)| down == n);
            let up = up.and_then(|(up, _)| ticket_chat::key(*up)).map(Ref::Here);
            if now.id != target_of(milestone) || (up.is_some() && up != *parent) {
                let title = &now.title;
                let why = format!(
                    "#{n} was filed before and is in {title} now. \
                     Its release and its epic stay as they are."
                );
                return Err(refuse(StatusCode::CONFLICT, &why));
            }
        }
        Ok(())
    }

    /// Those of `found` that are in a release, each with it and its epic, as
    /// the code host has them now: what the workshop last read may not know
    /// them yet.
    async fn placed_already(
        &self,
        f: &str,
        found: &[u64],
    ) -> Result<Vec<(u64, TargetName, Option<Ref<TicketKey>>)>, Box<Response<Out>>> {
        let mut placed = Vec::new();
        for &n in found {
            let read = match self.tickets.get().and_then(|t| t.sites.get(f)) {
                Some(site) => ticket_port::work_item(site, n).await,
                None => Ok(None),
            };
            let Ok(Some(item)) = read else {
                let why = format!(
                    "#{n} was filed before, but its release could not be read, so nothing \
                     was put in a release. Press File again."
                );
                eprintln!("industry-workshop: {f}: {why} {:?}", read.err());
                return Err(refuse(StatusCode::BAD_GATEWAY, &why));
            };
            let TicketDigest { target, parent, .. } = item.ticket.digest;
            placed.extend(target.map(|now| (n, now, parent)));
        }
        Ok(placed)
    }

    /// Wakes factory `f`'s sync, so that what was just written shows.
    fn wake_sync(&self, f: &str) {
        if let Some(tab) = self.board.tabs.get(f) {
            tab.sync.notify_one();
        }
    }

    /// `POST .../file`: a ticket as the person, with its sub-tickets linked
    /// as sub-issues, in the release of the epic it joins or in the backlog.
    /// Once per draft.
    ///
    /// Into an epic, as the prototype's `fileDraft` has it, the tickets
    /// join the epic's own parts: one ticket is one sub-issue of the epic,
    /// and sub-tickets are each a sub-issue of the epic, with no parent of
    /// their own. The answer's `number` and `url` then name the epic they
    /// joined. Outside an epic, sub-tickets are filed under a parent of
    /// their own, which is an epic from then on.
    async fn obeya_file<B>(&self, f: &str, person: &auth::Person, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let asked = match object(req).await {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let filing = match rules::filing(&asked) {
            Ok(x) => x,
            Err(why) => return error(StatusCode::BAD_REQUEST, &why),
        };
        let (number, title, slot) = match self.file_target(f, filing.epic) {
            Ok(x) => x,
            Err((status, why)) => return error(status, &why),
        };
        let Some(o) = self.obeya.get() else {
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        };
        // Known before anything is filed, and after the sign-in as 1.x
        // asked it: the release is put through them.
        let Some(sites) = self.milestone_sites(f) else {
            return error(StatusCode::SERVICE_UNAVAILABLE, NO_RELEASES);
        };
        let repos = lock(&self.board.known).repos.clone();
        if !repos.contains_key(f) {
            return error(StatusCode::NOT_FOUND, o.not_on());
        }
        let env = ticket_acts::Env {
            kept: &self.obeya_kept,
            store: &self.store,
            board: &self.board,
            repos: &repos,
            sites: self.tickets.get().map(|t| &t.sites),
            access: o,
            now: now(),
        };
        let joins = rules::joins_epic(&filing);
        let mut filed: Vec<Value> = Vec::new();
        let mut found: Vec<u64> = Vec::new();
        let head = (!joins).then_some((None, &filing.title, &filing.body));
        let issues: Vec<_> = head
            .into_iter()
            .chain(
                filing
                    .subs
                    .iter()
                    .enumerate()
                    .map(|(i, (t, b))| (Some(i + 1), t, b)),
            )
            .collect();
        // Every ticket before the first is filed, so a secret in a later
        // one leaves no earlier one filed and unlinked.
        if let Some(r) = issues
            .iter()
            .find_map(|(_, t, b)| ticket_acts::secret_refused(t.trim(), b))
        {
            return replied(r.status, StatusCode::INTERNAL_SERVER_ERROR, &r.body);
        }
        for (sub, t, b) in issues {
            let one = json!({
                "factory": f,
                "draft": rules::draft_id(&filing.draft, sub),
                "title": t,
                "body": b,
            });
            let person = &person.looked_up();
            let mut r = ticket_acts::file(&env, &one, person).await;
            if r.status != 200 {
                if !filed.is_empty() {
                    self.wake_sync(f);
                }
                if r.signed_out {
                    self.refused_by_provider(person);
                }
                // Only the person acts' wait is reworded: it gives a time.
                if r.status == 409 && r.error() == Some(ticket_acts::PRESS_WAITS) {
                    r.body = json!(problem_body(StatusCode::CONFLICT, FILING_UNDER_WAY, &()));
                }
                return replied(r.status, StatusCode::INTERNAL_SERVER_ERROR, &r.body);
            }
            let again = r.body.as_object_mut().and_then(|b| b.remove("found"));
            found.extend(again.and(r.body["number"].as_u64()));
            filed.push(r.body);
        }
        let numbers: Vec<u64> = filed.iter().filter_map(|v| v["number"].as_u64()).collect();
        if numbers.len() != filed.len() || numbers.is_empty() {
            self.wake_sync(f);
            return error(StatusCode::BAD_GATEWAY, "The new ticket could not be read.");
        }
        let these = (&numbers[..], &found[..]);
        let to = (sites, number, title.as_str());
        let settled = self.settle_filed(f, person, &filing, these, to).await;
        // Whatever of it was lost, the tickets are there for the next sync.
        self.wake_sync(f);
        if let Err(r) = settled {
            return *r;
        }
        let (head, subs) = match filing.epic.filter(|_| joins) {
            Some(e) => (
                json!({
                    "number": e,
                    "url": filed[0]["url"].as_str().map(|u| rules::sibling_url(u, e)),
                }),
                &filed[..],
            ),
            None => (filed[0].clone(), &filed[1..]),
        };
        json_answer(
            StatusCode::OK,
            &json!({
                "number": head["number"],
                "url": head["url"],
                "subs": subs,
                "epic": filing.epic,
                "release": { "slot": slot, "title": title },
            }),
        )
    }

    /// `GET .../events`: one person's stream of factory `f`. The queue at
    /// once and on each change, hints to read the tickets, the releases or
    /// a ticket again. It joins no presence. A session that ended ends it with
    /// `signed_out`; the right to read is looked at by its [`streams`] watch.
    fn obeya_events(self: Arc<Self>, f: &str, session: String) -> Response<Out> {
        let mut changes = self.board.changes.subscribe();
        let (tx, rx) = mpsc::channel(16);
        let app = Arc::clone(&self);
        let f = f.to_owned();
        tokio::spawn(async move {
            let live = |app: &App| {
                let obeya = settings::view::annex::NAME;
                app.people.frame_alive(obeya, &session, Moment::now())
            };
            let send =
                |app: Arc<App>, tx: mpsc::Sender<Bytes>, events: Vec<(&'static str, Value)>| {
                    let f = f.clone();
                    async move {
                        for (name, data) in events {
                            let data = if name == "queue" {
                                match app.queue_json(&f) {
                                    Ok(q) => q,
                                    Err(_) => continue,
                                }
                            } else {
                                data
                            };
                            tx.send(event(name, None, &data)).await.map_err(|_| ())?;
                        }
                        Ok::<(), ()>(())
                    }
                };
            if send(Arc::clone(&app), tx.clone(), vec![("queue", Value::Null)])
                .await
                .is_err()
            {
                return;
            }
            let mut tick =
                tokio::time::interval_at(tokio::time::Instant::now() + STREAM_TICK, STREAM_TICK);
            loop {
                let events = tokio::select! {
                    () = tx.closed() => return,
                    r = changes.recv() => match r {
                        Ok(c) => match told(&c, &f) {
                            Some(m) if live(&app) => {
                                if tx.send(m).await.is_err() {
                                    return;
                                }
                                Vec::new()
                            }
                            _ => hints(&c, &f),
                        },
                        Err(broadcast::error::RecvError::Lagged(_)) => vec![
                            ("queue", Value::Null),
                            ("tickets", json!({})),
                            ("releases", json!({})),
                        ],
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    _ = tick.tick() => {
                        if live(&app) && tx.send(Bytes::from_static(b": keep\n\n")).await.is_err() {
                            return;
                        }
                        Vec::new()
                    }
                };
                if !live(&app) {
                    let _ = tx.send(signed_out()).await;
                    return;
                }
                if !events.is_empty() && send(Arc::clone(&app), tx.clone(), events).await.is_err() {
                    return;
                }
            }
        });
        let mut r = Response::new(axum::body::Body::new(Sse(rx)));
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        h.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The note names what was placed and what was not with our own reason, ten at the
    /// most, and says of a filling that is stuck that nobody has to do it over.
    #[test]
    fn the_note_of_a_filling_says_what_was_left_out() {
        let r = |tickets: &[u64], left, stuck| workshop_sync::milestones::Refilled {
            release: "0.11 Kirkas Kettu".into(),
            tickets: tickets.to_vec(),
            left,
            stuck,
        };
        let left = |issue| Left {
            issue,
            why: Why::TakenBack("jules".into()),
        };
        let placed =
            "The next release, 0.11 Kirkas Kettu, was filled from the backlog with #9, #12";
        assert_eq!(filled(&r(&[9, 12], vec![], None)), placed);
        let one = "#7: jules took it out of a milestone";
        let want = format!("{placed}. Not placed: {one}");
        assert_eq!(filled(&r(&[9, 12], vec![left(7)], None)), want);
        let want =
            format!("The next release, 0.11 Kirkas Kettu, was not filled. Not placed: {one}");
        assert_eq!(filled(&r(&[], vec![left(7)], None)), want);
        let many = filled(&r(&[9], (20..33).map(left).collect(), None));
        assert!(
            many.ends_with("#29: jules took it out of a milestone; and 3 more"),
            "{many}"
        );
        let stuck = filled(&r(&[], vec![], Some(Why::NotAllowed)));
        let want = "The next release, 0.11 Kirkas Kettu, is not filled yet: industry is not \
                    allowed to move tickets. Industry tries again by itself";
        assert_eq!(stuck, want);
    }

    /// Who may write is asked anew when the clock was set by an hour.
    #[test]
    fn a_clock_set_by_an_hour_ends_what_is_kept_of_a_writer() {
        let d = testing::TestDir::new("workshop-writers");
        let store = Arc::new(Store::open(&d.path().join("w.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        let jules = BTreeSet::from(["jules".to_owned()]);
        for may in [true, false] {
            for (by, known) in [(0, true), (-3600, false), (3600, false)] {
                let of = ("acme/acme-web".to_owned(), "jules".to_owned());
                lock(&app.writers).insert(of, (now() + by, may));
                let (writers, unknown) = app.kept_writers("acme/acme-web", &jules);
                assert_eq!(unknown.is_empty(), known, "{by} {may}");
                assert_eq!(!writers.is_empty(), known && may, "{by} {may}");
            }
        }
    }

    #[test]
    fn a_stream_hears_its_factory_alone() {
        let f = "acme-web";
        let names =
            |c: Change| -> Vec<&'static str> { hints(&c, f).into_iter().map(|(n, _)| n).collect() };
        assert_eq!(
            names(Change::Queue(f.into())),
            ["queue", "tickets", "releases"]
        );
        assert!(names(Change::Queue("acme-api".into())).is_empty());
        assert_eq!(names(Change::Releases(f.into())), ["releases"]);
        assert!(names(Change::Releases("acme-api".into())).is_empty());
        assert_eq!(names(Change::Ticket(f.into(), 7)), ["ticket"]);
        assert!(names(Change::Ticket("acme-api".into(), 7)).is_empty());
        assert!(names(Change::Presence(f.into())).is_empty());
        assert!(names(Change::Waits(f.into())).is_empty());
        assert!(names(Change::Usage).is_empty());
    }

    #[test]
    fn an_event_is_told_to_its_factory_s_stream_alone() {
        use wire::events::{CycleId, CycleStarted, Envelope, How, Source, rfc3339};
        let p = CycleStarted::new(
            CycleId::read("431-1").unwrap(),
            wire::events::BlueprintNo::new(431).unwrap(),
            rfc3339::read("2026-11-18T11:20:00Z").unwrap(),
            How::Hand,
        );
        let bare = Envelope::new(p);
        let env = bare.clone().from(Source::new("acme-web").unwrap());
        let told = |e: &Envelope, f: &str| {
            told(&Change::Event(Box::new(e.clone())), f)
                .map(|b| String::from_utf8(b.to_vec()).unwrap())
        };
        let got = told(&env, "acme-web").unwrap();
        let data = serde_json::to_string(&env).unwrap();
        assert_eq!(
            got,
            format!(
                "id: acme-web cycle.started 431-1\n\
                 event: cycle.started\ndata: {data}\n\n"
            )
        );
        assert_eq!(told(&env, "acme-api"), None);
        assert_eq!(told(&bare, "acme-web"), None, "no source, no stream");
        assert!(hints(&Change::Event(Box::new(env)), "acme-web").is_empty());
        assert_eq!(
            super::told(&Change::Queue("acme-web".into()), "acme-web"),
            None
        );
    }

    #[test]
    fn a_ticket_hint_names_the_ticket_and_nothing_else() {
        let got = hints(&Change::Ticket("acme-web".into(), 431), "acme-web");
        assert_eq!(got, vec![("ticket", json!({ "issue": 431 }))]);
    }
}

/// Who chose the moves of a press: the plan of Auto release, or the person one by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moves {
    Plan,
    Person,
}

/// The most tickets left out that the note of a filling names one by one: the Milestones
/// view has them all.
const LEFT_NAMED: usize = 10;

/// The note of a filling: what it placed, what it did not and why, or that it is stuck.
fn filled(r: &workshop_sync::milestones::Refilled) -> String {
    let named: Vec<String> = r.tickets.iter().map(|n| format!("#{n}")).collect();
    let mut said = if let Some(why) = &r.stuck {
        format!(
            "The next release, {}, is not filled yet: {}. Industry tries again by itself",
            r.release,
            match why {
                Why::NotAllowed => "industry is not allowed to move tickets",
                _ => "the code host takes no move of a ticket",
            }
        )
    } else if named.is_empty() {
        format!("The next release, {}, was not filled", r.release)
    } else {
        let named = named.join(", ");
        format!(
            "The next release, {}, was filled from the backlog with {named}",
            r.release
        )
    };
    let one = |l: &Left| format!("#{}: {}", l.issue, l.why.said());
    let left: Vec<String> = r.left.iter().take(LEFT_NAMED).map(one).collect();
    if !left.is_empty() {
        said.push_str(". Not placed: ");
        said.push_str(&left.join("; "));
    }
    let more = r.left.len().saturating_sub(LEFT_NAMED);
    if more > 0 {
        said.push_str(&format!("; and {more} more"));
    }
    said
}
