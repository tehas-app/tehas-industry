//! A ticket's flow for Obeya's debug output, and that output filed as an
//! issue as the person (tehas-obeya#34). Obeya shows both only behind its
//! own experimental setting; industry answers them for any signed-in
//! reader of the factory, and keeps nothing more for them.
//!
//! - `GET .../ticket/<n>/debug`: the flow, verbatim (`workshop_sync::flow`), as
//!   `{"api": 1, "issue", "events", "capped", "unread"}`. Each event is
//!   `{"at", "who", "kind", ...}`, `at` in RFC 3339 to the second, oldest
//!   first:
//!   - `label` `{action: "added"|"removed", label}`, from the ticket's
//!     history as the board reads it;
//!   - `comment` `{id, url, body, by_bot}`, every comment whole, its
//!     markers after its text;
//!   - `state` `{from, to, says, read_from: "factory"|"app"|"person"}`, each
//!     state industry kept, or one `state_now` `{state}` when it kept none;
//!   - `press` `{press_kind: null, choice: null, words, wrote: {what:
//!     "comment", url}, refused: null}`, each press that reached the forge;
//!   - `factory` `{from, plan_line,
//!     turn, started, ended, input}`, `plan_line` the factory's line whole,
//!     `from` the tool it came from (`mcp::FactoryTool::Sessions` or
//!     `Status`, by its name).
//!
//!   Every text is masked (`redact::mask`) and cut at 64 KiB; past
//!   2 MiB the oldest events are left out. `capped` says either happened.
//!   `unread` names the reads that failed: `states`, `presses`, and the
//!   factory's sessions and status by their tools' names. The sessions are
//!   named too where a run may be missing from them, or where the word on the
//!   cycle at work is old.
//! - `GET .../report`: `{"can", "repo", "private"}`, whether the person may
//!   file in `report::REPO`.
//! - `POST .../report` `{"title", "expected", "instead", "body"}`: the output
//!   filed there with their own token, `{"url", "number", "repo",
//!   "private"}`. A workshop with no Obeya set up keeps no site of
//!   `report::REPO`, and refuses with `report::NO_OBEYA`. A filing whose
//!   answer was lost or did not read may have been made: the person is told
//!   so and where to look (`report::maybe_filed`), never that it failed.
//!
//! The reads go through tehas's ports on the factory's site as the App. A
//! filing of the report is a press as the person, whose token the
//! workshop's lender lends to the adapter host for the pass alone.

use std::num::NonZeroU32;

use port_site::{callers, pass};
use tehas_ports::{
    Actor, BoardAsk, Body, Depth, HappenedKind, NewTicket, Outcome, Priority, Site, Unread, Window,
    WorkItem,
};

use super::*;
use crate::report;
use mcp::FactoryTool;
use workshop_sync::Event;
use workshop_sync::obeya as rules;
use workshop_sync::open_work::Speaker;

/// How many of the newest comments, and of the newest marks put on and of
/// those taken off, are read. Past them the oldest are left out, and the
/// answer says `capped`.
const TIMELINE: NonZeroU32 = NonZeroU32::new(1000).unwrap();
/// How many comments a ticket with one too large to give whole is read
/// with, each cut.
const NOTES_CUT: u8 = 100;
/// How long the factory API is waited on for the flow.
const FACTORY_WAIT: Duration = Duration::from_secs(10);
/// How long what GitHub said of a person's filing in `report::REPO` is
/// used again, in seconds.
const REPORTERS_KEEP: i64 = 10 * 60;
/// The most a filing's request holds: the output, escaped, and the rest.
pub(super) const REPORT_REQUEST_MAX: usize = report::OUTPUT_MAX * 2 + (64 << 10);
const NO_TICKET: &str = "There is no such ticket here.";
const UNREAD_TIMELINE: &str = "The ticket's history could not be read.";
const NOT_FILED: &str = "The issue could not be filed. Try again in a minute.";

/// What a person is told when nobody could say whether they may file.
fn unasked() -> String {
    format!(
        "{} could not say whether your account can open issues there.",
        port_site::entry::label()
    )
}

impl App {
    /// `GET .../ticket/<n>/debug`: what the forge, industry's store and the
    /// factory API say happened to ticket `n`, oldest first. What could not
    /// be read is named in `unread`, never guessed.
    pub(super) async fn obeya_debug(&self, f: &str, n: &str) -> Response<Out> {
        let (t, setup, n) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let issue = match self.read_issue(t, setup, n, Age::Recent).await {
            Ok(Some(i)) => i,
            Ok(None) => return error(StatusCode::NOT_FOUND, NO_TICKET),
            Err(e) => {
                eprintln!("industry-workshop: {f} #{n}: the debug output: {e}");
                return error(StatusCode::BAD_GATEWAY, UNREAD_TIMELINE);
            }
        };
        let Some(site) = self.tickets.get().and_then(|t| t.sites.get(f)).cloned() else {
            return error(StatusCode::BAD_GATEWAY, UNREAD_TIMELINE);
        };
        let consoles = self.consoles.get().and_then(|c| c.get(f)).cloned();
        let factory = async {
            let Some(c) = consoles else {
                return (
                    Err("no factory API".to_owned()),
                    Err("no factory API".to_owned()),
                );
            };
            tokio::join!(waited(c.runs(n)), waited(c.status()))
        };
        let (timeline, (sessions, status)) = tokio::join!(timeline(&site, n), factory);
        let timeline = match timeline {
            Ok(Some(mut t)) => {
                self.board.settle(f, &mut t, now());
                t
            }
            Ok(None) | Err(Outcome::NotFound) => return error(StatusCode::NOT_FOUND, NO_TICKET),
            Err(o) => {
                eprintln!(
                    "industry-workshop: {f} #{n}: the timeline: {}",
                    workshop_sync::open_work::outcome_clause(&o, Speaker::Operator)
                );
                return error(StatusCode::BAD_GATEWAY, UNREAD_TIMELINE);
            }
        };
        let more = timeline.ticket.history.more || timeline.ticket_comments().more;
        let mut unread: Vec<&str> = Vec::new();
        let mut note = |what: &'static str, e: &str| {
            eprintln!("industry-workshop: {f} #{n}: the debug output's {what}: {e}");
            unread.push(what);
        };
        // Runs with a doubt are listed, and the list is named as one that was not read whole.
        let sessions = sessions.map(|runs| {
            let (lines, doubts) = runs.list();
            if !doubts.is_empty() {
                let said: Vec<String> = doubts.iter().map(ToString::to_string).collect();
                note(FactoryTool::Sessions.name(), &said.join("; "));
            }
            lines
        });
        let sessions = sessions
            .inspect_err(|e| note(FactoryTool::Sessions.name(), e))
            .ok();
        let status = status
            .inspect_err(|e| note(FactoryTool::Status.name(), e))
            .ok();
        let history = match self.store.ticket(f, n) {
            Ok(h) => h.map(|(_, h)| h).unwrap_or_default(),
            Err(e) => {
                note("states", &e);
                Vec::new()
            }
        };
        let presses = self.store.presses(f, n).unwrap_or_else(|e| {
            note("presses", &e);
            Vec::new()
        });
        let at = now();
        let states = if history.is_empty() {
            let (waits, unnamed, _) = self.waits_of(f, n);
            let now_is = ticket_chat::item_state(&issue, setup.managed(), &waits, unnamed);
            vec![workshop_sync::state_now(at, rules::kind(&now_is))]
        } else {
            workshop_sync::state_events(&history)
        };
        let events: Vec<Event> = workshop_sync::merge(vec![
            workshop_sync::timeline_events(
                &timeline,
                &setup.machine,
                &|m| site.mark_name(m),
                &|m| site.marker_text(m),
            ),
            states,
            workshop_sync::press_events(&presses),
            workshop_sync::factory_events(sessions.as_ref(), status.as_ref(), n, at),
        ]);
        let mut v = workshop_sync::answer(n, &events, workshop_sync::ANSWER_MAX);
        if more {
            v["capped"] = json!(true);
        }
        v["unread"] = json!(unread);
        json_answer(StatusCode::OK, &v)
    }

    /// Whether `person` may open issues in [`report::REPO`], asked of GitHub
    /// as them through the report's site, and whether it is private:
    /// `Some(private)` when they may. Kept [`REPORTERS_KEEP`] unless
    /// `fresh`. A person with no token, or a workshop with no report site,
    /// may not.
    async fn reporter(
        &self,
        person: &auth::Person,
        fresh: bool,
    ) -> Result<Option<bool>, Box<Response<Out>>> {
        if person.token().is_empty() {
            return Ok(None);
        }
        let Some(site) = self.report_site.get().cloned() else {
            return Ok(None);
        };
        // For this sign-in alone.
        let key = person.key().to_owned();
        let at = now();
        if !fresh
            && let Some((when, got)) = lock(&self.reporters).get(&key)
            && ticket_acts::within(*when, at, REPORTERS_KEEP)
        {
            return Ok(*got);
        }
        let person = &person.looked_up();
        let me = Actor::Person(self.hold_person(person));
        let asked = pass::blocking(&site, callers::WORKSHOP_REPORT, move |h| {
            h.code_host(&me)?.facts()
        })
        .await;
        let got = match asked {
            Ok(facts) => (facts.tracker_on && !facts.archived).then_some(!facts.public),
            Err(Outcome::Forbidden | Outcome::NotFound) => None,
            Err(Outcome::SignedOut) => {
                self.refused_by_provider(person);
                return Err(refuse(StatusCode::UNAUTHORIZED, "sign in first"));
            }
            Err(o) => {
                eprintln!(
                    "industry-workshop: {}: {}",
                    report::REPO,
                    workshop_sync::open_work::outcome_clause(&o, Speaker::Operator)
                );
                return Err(refuse(StatusCode::BAD_GATEWAY, &unasked()));
            }
        };
        let mut reporters = lock(&self.reporters);
        // The clock is read under the lock: others were answered during the wait.
        let swept = now();
        reporters.retain(|_, (when, _)| ticket_acts::within(*when, swept, REPORTERS_KEEP));
        reporters.insert(key, (at, got));
        Ok(got)
    }

    /// `GET .../report`: `{"can", "repo", "private"}`, whether the person
    /// may file a debug output in [`report::REPO`].
    pub(super) async fn obeya_report_can(&self, person: &auth::Person) -> Response<Out> {
        match self.reporter(person, false).await {
            Ok(got) => json_answer(
                StatusCode::OK,
                &json!({
                    "can": got.is_some(),
                    "repo": report::REPO,
                    // What the person cannot see is taken for private.
                    "private": got.unwrap_or(true),
                }),
            ),
            Err(r) => *r,
        }
    }

    /// `POST .../report {"title", "expected", "instead", "body"}`: the debug
    /// output filed as an issue in [`report::REPO`] as the person, with
    /// their own token and never the App's, its access asked again first.
    /// `{"url", "number", "repo", "private"}`.
    pub(super) async fn obeya_report<B>(
        &self,
        person: &auth::Person,
        req: Request<B>,
    ) -> Response<Out>
    where
        B: hyper::body::Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let body = match read_body_up_to(req, REPORT_REQUEST_MAX).await {
            Ok(b) => b,
            Err(r) => return *r,
        };
        let Some(v) = serde_json::from_slice::<Value>(&body)
            .ok()
            .filter(Value::is_object)
        else {
            return error(StatusCode::BAD_REQUEST, "the body is not a JSON object");
        };
        let r = match report::report_of(&v) {
            Ok(r) => r,
            Err(why) => return error(StatusCode::BAD_REQUEST, why),
        };
        // A workshop with no Obeya set up keeps no report site: the person
        // is told so, and nothing is asked or filed.
        let Some(site) = self.report_site.get().cloned() else {
            return error(StatusCode::FORBIDDEN, report::NO_OBEYA);
        };
        let private = match self.reporter(person, true).await {
            Ok(Some(p)) => p,
            Ok(None) => return error(StatusCode::FORBIDDEN, &report::cannot_file()),
            Err(r) => return *r,
        };
        let person = &person.looked_up();
        let me = Actor::Person(self.hold_person(person));
        let new = NewTicket {
            title: report::title(&r),
            text: Body::Text(report::body(&r)),
            markers: Vec::new(),
            marks: Vec::new(),
            kind: None,
            priority: Priority::Normal,
            target: None,
            parent: None,
        };
        let filed = pass::blocking(&site, callers::WORKSHOP_REPORT, move |h| {
            h.ticket_writes(&me)?.file(&new)
        })
        .await;
        match filed {
            Ok(posted) => match workshop_sync::open_work::number_of(&posted.id) {
                Some(number) => json_answer(
                    StatusCode::OK,
                    &json!({"url": posted.link.as_str(), "number": number,
                            "repo": report::REPO, "private": private}),
                ),
                // An answer to a filing that was made.
                None => error(StatusCode::BAD_GATEWAY, &report::maybe_filed()),
            },
            Err(Outcome::SignedOut) => {
                self.refused_by_provider(person);
                error(StatusCode::UNAUTHORIZED, "sign in first")
            }
            Err(Outcome::Forbidden | Outcome::NotFound) => {
                lock(&self.reporters).remove(person.key());
                error(StatusCode::FORBIDDEN, &report::cannot_file())
            }
            Err(o) => {
                eprintln!(
                    "industry-workshop: filing in {}: {}",
                    report::REPO,
                    workshop_sync::open_work::outcome_clause(&o, Speaker::Operator)
                );
                if ticket_acts::may_have_filed(&o) {
                    error(StatusCode::BAD_GATEWAY, &report::maybe_filed())
                } else {
                    error(StatusCode::BAD_GATEWAY, NOT_FILED)
                }
            }
        }
    }
}

/// A factory read, given [`FACTORY_WAIT`] to answer.
async fn waited<T>(read: workshop_sync::ticket_chat::Fut<'_, T>) -> Result<T, String> {
    tokio::time::timeout(FACTORY_WAIT, read)
        .await
        .unwrap_or_else(|_| Err("no answer in time".to_owned()))
}

/// Ticket `n`'s comments and the marks put on and taken off it, the
/// newest [`TIMELINE`] of each, read as the App through the factory's
/// site, once the reader's gate has said the person may see the debug
/// output: the host refuses the board to a person's handle, so this read
/// has no person's spelling. None when there is no such ticket.
async fn timeline(site: &Arc<dyn Site>, n: u64) -> Result<Option<WorkItem>, Outcome> {
    let Some(key) = ticket_chat::key(n) else {
        return Ok(None);
    };
    let mut ask = BoardAsk::new(Depth::Last { notes: TIMELINE });
    ask.history_by_kind = vec![
        (HappenedKind::Marked, Window::Last(TIMELINE)),
        (HappenedKind::Unmarked, Window::Last(TIMELINE)),
    ];
    let got = pass::blocking(site, callers::WORKSHOP_REPORT, move |h| {
        let mut board = h.board(&Actor::Ours(tehas_ports::Scope::Read))?;
        match board.work_item(&key, &ask) {
            // A comment too large to give whole: every comment cut to the
            // adapter's bound, and the answer says `capped`.
            Err(Outcome::Unread(Unread::TooLarge)) => {
                ask.depth = Depth::Cut { notes: NOTES_CUT };
                let mut item = board.work_item(&key, &ask)?;
                item.ticket.history.more = true;
                Ok(item)
            }
            got => got,
        }
    })
    .await;
    match got {
        Ok(item) => Ok(Some(item)),
        Err(Outcome::NotFound) => Ok(None),
        Err(o) => Err(o),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Gate, Op, World};

    /// Whether somebody may file a report is asked anew when the clock was
    /// set by an hour, and what is kept of others goes too.
    #[tokio::test]
    async fn a_clock_set_by_an_hour_ends_what_is_kept_of_a_reporter() {
        let d = testing::TestDir::new("workshop-reporters");
        let workshop = |db: &str, site: Arc<dyn Site>| {
            let store = Arc::new(Store::open(&d.path().join(db)).unwrap());
            let app = App::new(store, broadcast::channel(16).0, Vec::new());
            app.sign_in_with(Sites::new("http://industry.example.org".to_owned()));
            app.keep_report_site(site);
            app
        };
        let jules = auth::Person::new("jules".into(), "gho_fakeuser".into());
        let world = World::new().person(jules.key(), "jules");
        let facts = Op::CodeHost(CodeHostOp::Facts);
        let site = Faulty::new(FakeSite::new(&world)).on(facts, Fault::Unreachable);
        let app = workshop("away.db", Arc::new(site));
        for (by, known) in [(0, true), (-3600, false), (3600, false)] {
            let kept = (now() + by, Some(true));
            lock(&app.reporters).insert(jules.key().to_owned(), kept);
            let got = app.reporter(&jules, false).await.ok();
            assert_eq!(got == Some(Some(true)), known, "{by}");
        }
        let app = workshop("there.db", Arc::new(FakeSite::new(&world)));
        lock(&app.reporters).insert("another".to_owned(), (now() + 3600, None));
        assert!(app.reporter(&jules, false).await.is_ok());
        assert_eq!(lock(&app.reporters).len(), 1, "the other's stayed");

        // What was answered of another during a slow read stays.
        let gate = Gate::new();
        let site = Faulty::new(FakeSite::new(&world)).on(facts, Fault::Held(gate));
        let app = workshop("slow.db", Arc::new(site));
        let slow = Arc::clone(&app);
        let read = tokio::spawn(async move { slow.reporter(&jules, false).await.is_ok() });
        tokio::task::spawn_blocking(move || gate.arrived())
            .await
            .unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        lock(&app.reporters).insert("another".to_owned(), (now(), None));
        gate.open();
        assert!(read.await.unwrap());
        assert!(lock(&app.reporters).contains_key("another"), "it went");
    }
}
