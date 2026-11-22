//! A ticket's flow for Obeya's debug output, and that output filed as an
//! issue as the person (tehas-obeya#34). Obeya shows both only behind its
//! own experimental setting; industry answers them for any signed-in
//! reader of the factory, and keeps nothing more for them.
//!
//! - `GET .../ticket/<n>/debug`: the flow, verbatim (`workshop_sync::flow`), as
//!   `{"api": 1, "issue", "events", "capped", "unread"}`. Each event is
//!   `{"at", "who", "kind", ...}`, `at` in RFC 3339 to the second, oldest
//!   first:
//!   - `label` `{action: "added"|"removed", label}`, from the forge's
//!     timeline;
//!   - `comment` `{id, url, body, by_bot}`, every comment whole;
//!   - `edit` `{comment_id, editor, ticked, from: "history"|"last_edit"}`,
//!     each edit of a comment with boxes;
//!   - `state` `{from, to, says, read_from: "factory"|"app"|"person"}`, each
//!     state industry kept, or one `state_now` `{state}` when it kept none;
//!   - `press` `{press_kind: null, choice: null, words, wrote: {what:
//!     "comment", url}, refused: null}`, each press that reached the forge;
//!   - `factory` `{from: "factory_sessions"|"factory_status", plan_line,
//!     turn, started, ended, input}`, `plan_line` the factory's line whole.
//!
//!   Every text is masked (`scrub::mask_secrets`) and cut at 64 KiB; past
//!   2 MiB the oldest events are left out. `capped` says either happened.
//!   `unread` names the reads that failed: `edits`, `states`, `presses`,
//!   `factory_sessions`, `factory_status`.
//! - `GET .../report`: `{"can", "repo", "private"}`, whether the person may
//!   file in `report::REPO`.
//! - `POST .../report` `{"title", "expected", "instead", "body"}`: the output
//!   filed there with their own token, `{"url", "number", "repo",
//!   "private"}`.

use super::*;
use crate::report;
use workshop_sync::flow::{self, Event};
use workshop_sync::obeya as rules;

/// How many pages of 100 of the forge's timeline are read. Past them the
/// newest events are not read, and the answer says `capped`.
const TIMELINE_PAGES: u32 = 20;
/// How long the factory API is waited on for the flow.
const FACTORY_WAIT: Duration = Duration::from_secs(10);
/// How long what GitHub said of a person's filing in `report::REPO` is
/// used again, in seconds.
const REPORTERS_KEEP: i64 = 10 * 60;
/// The most a filing's request holds: the output, escaped, and the rest.
const REPORT_REQUEST_MAX: usize = report::OUTPUT_MAX * 2 + (64 << 10);
const NO_TICKET: &str = "There is no such ticket here.";
const UNREAD_TIMELINE: &str = "The ticket's history could not be read.";
const UNASKED: &str = "GitHub could not say whether your account can open issues there.";
const NOT_FILED: &str = "The issue could not be filed. Try again in a minute.";

/// The forge's timeline of issue `n`, as the person reads it: its events,
/// whether more remain past [`TIMELINE_PAGES`], or the status GitHub
/// refused it with.
enum Timeline {
    Read(Vec<Value>, bool),
    Refused(u16),
    Failed(String),
}

impl App {
    /// `GET .../ticket/<n>/debug`: what the forge, industry's store and the
    /// factory API say happened to ticket `n`, oldest first. What could not
    /// be read is named in `unread`, never guessed.
    pub(super) async fn obeya_debug(
        &self,
        f: &str,
        n: &str,
        person: &auth::Person,
    ) -> Response<Out> {
        let (t, setup, n) = match self.ticket_of(f, n) {
            Ok(x) => x,
            Err(r) => return *r,
        };
        let Some(auth) = self.auth.get() else {
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        };
        let issue = match self.read_issue(t, setup, n, Age::Recent).await {
            Ok(Some(i)) => i,
            Ok(None) => return error(StatusCode::NOT_FOUND, NO_TICKET),
            Err(e) => {
                eprintln!("industry-workshop: {f} #{n}: the debug output: {e}");
                return error(StatusCode::BAD_GATEWAY, UNREAD_TIMELINE);
            }
        };
        let gh = auth.gh();
        let consoles = self.consoles.get().and_then(|c| c.get(f)).cloned();
        let factory = async {
            let Some(c) = consoles else {
                return (
                    Err("no factory API".to_owned()),
                    Err("no factory API".to_owned()),
                );
            };
            let wait = |r| async move {
                tokio::time::timeout(FACTORY_WAIT, r)
                    .await
                    .unwrap_or_else(|_| Err("no answer in time".to_owned()))
            };
            tokio::join!(wait(c.sessions(n)), wait(c.status()))
        };
        let (timeline, edits, (sessions, status)) = tokio::join!(
            timeline(gh, &setup.repo, n, person.token()),
            gh.comment_edits(&setup.repo, n),
            factory,
        );
        let (timeline, more) = match timeline {
            Timeline::Read(t, more) => (t, more),
            Timeline::Refused(401) => {
                auth.end_login(&person.login);
                return error(StatusCode::UNAUTHORIZED, "sign in first");
            }
            Timeline::Refused(404) => return error(StatusCode::NOT_FOUND, NO_TICKET),
            Timeline::Refused(s) => {
                eprintln!("industry-workshop: {f} #{n}: the timeline: GitHub answered {s}");
                return error(StatusCode::BAD_GATEWAY, UNREAD_TIMELINE);
            }
            Timeline::Failed(e) => {
                eprintln!("industry-workshop: {f} #{n}: the timeline: {e}");
                return error(StatusCode::BAD_GATEWAY, UNREAD_TIMELINE);
            }
        };
        let mut unread: Vec<&str> = Vec::new();
        let mut note = |what: &'static str, e: &str| {
            eprintln!("industry-workshop: {f} #{n}: the debug output's {what}: {e}");
            unread.push(what);
        };
        let edits = edits.unwrap_or_else(|e| {
            note("edits", &e);
            Vec::new()
        });
        let sessions = sessions.unwrap_or_else(|e| {
            note("factory_sessions", &e);
            Value::Null
        });
        let status = status.unwrap_or_else(|e| {
            note("factory_status", &e);
            Value::Null
        });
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
            let now_is = ticket_chat::state(&issue, setup.managed(), &waits, unnamed);
            vec![flow::state_now(at, rules::kind(&now_is))]
        } else {
            flow::state_events(&history)
        };
        let events: Vec<Event> = flow::merge(vec![
            flow::timeline_events(&timeline, &setup.machine),
            flow::edit_events(&edits),
            states,
            flow::press_events(&presses),
            flow::factory_events(&sessions, &status, n, at),
        ]);
        let mut v = flow::answer(n, &events, flow::ANSWER_MAX);
        if more {
            v["capped"] = json!(true);
        }
        v["unread"] = json!(unread);
        json_answer(StatusCode::OK, &v)
    }

    /// Whether `person` may open issues in [`report::REPO`], asked of GitHub
    /// with their own token, and whether it is private: `Some(private)`
    /// when they may. Kept [`REPORTERS_KEEP`] unless `fresh`. A person with
    /// no token may not.
    async fn reporter(
        &self,
        person: &auth::Person,
        fresh: bool,
    ) -> Result<Option<bool>, Box<Response<Out>>> {
        if person.token().is_empty() {
            return Ok(None);
        }
        let Some(auth) = self.auth.get() else {
            return Ok(None);
        };
        let key = person.login.to_ascii_lowercase();
        let at = now();
        if !fresh
            && let Some((when, got)) = lock(&self.reporters).get(&key)
            && at - when < REPORTERS_KEEP
        {
            return Ok(*got);
        }
        let asked = auth
            .gh()
            .as_person(
                Method::GET,
                &format!("/repos/{}", report::REPO),
                person.token(),
                None,
            )
            .await;
        let got = match asked {
            Ok((200, v)) => (v["has_issues"].as_bool() != Some(false)
                && v["archived"].as_bool() != Some(true))
            .then(|| v["private"].as_bool() != Some(false)),
            Ok((403 | 404, _)) => None,
            Ok((401, _)) => {
                auth.end_login(&person.login);
                return Err(refuse(StatusCode::UNAUTHORIZED, "sign in first"));
            }
            Ok((s, _)) => {
                eprintln!("industry-workshop: {}: GitHub answered {s}", report::REPO);
                return Err(refuse(StatusCode::BAD_GATEWAY, UNASKED));
            }
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", report::REPO);
                return Err(refuse(StatusCode::BAD_GATEWAY, UNASKED));
            }
        };
        lock(&self.reporters).insert(key, (at, got));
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
    pub(super) async fn obeya_report(
        &self,
        person: &auth::Person,
        req: Request<Incoming>,
    ) -> Response<Out> {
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
        let private = match self.reporter(person, true).await {
            Ok(Some(p)) => p,
            Ok(None) => return error(StatusCode::FORBIDDEN, &report::cannot_file()),
            Err(r) => return *r,
        };
        let Some(auth) = self.auth.get() else {
            return error(StatusCode::UNAUTHORIZED, "sign in first");
        };
        let filed = auth
            .gh()
            .as_person(
                Method::POST,
                &format!("/repos/{}/issues", report::REPO),
                person.token(),
                Some(json!({"title": report::title(&r), "body": report::body(&r)})),
            )
            .await;
        match filed {
            Ok((201, v)) => match (v["html_url"].as_str(), v["number"].as_u64()) {
                (Some(url), Some(number)) => json_answer(
                    StatusCode::OK,
                    &json!({"url": url, "number": number, "repo": report::REPO,
                            "private": private}),
                ),
                _ => error(StatusCode::BAD_GATEWAY, NOT_FILED),
            },
            Ok((401, _)) => {
                auth.end_login(&person.login);
                error(StatusCode::UNAUTHORIZED, "sign in first")
            }
            Ok((403 | 404, _)) => {
                lock(&self.reporters).remove(&person.login.to_ascii_lowercase());
                error(StatusCode::FORBIDDEN, &report::cannot_file())
            }
            Ok((s, _)) => {
                eprintln!(
                    "industry-workshop: filing in {}: GitHub answered {s}",
                    report::REPO
                );
                error(StatusCode::BAD_GATEWAY, NOT_FILED)
            }
            Err(e) => {
                eprintln!("industry-workshop: filing in {}: {e}", report::REPO);
                error(StatusCode::BAD_GATEWAY, NOT_FILED)
            }
        }
    }
}

/// The forge's REST timeline of issue `n` of `repo`, read with `token`,
/// oldest first.
async fn timeline(gh: &Gh, repo: &str, n: u64, token: &str) -> Timeline {
    let mut events = Vec::new();
    for page in 1..=TIMELINE_PAGES {
        let path = format!("/repos/{repo}/issues/{n}/timeline?per_page=100&page={page}");
        let (status, v) = match gh.as_person(Method::GET, &path, token, None).await {
            Ok(x) => x,
            Err(e) => return Timeline::Failed(e),
        };
        if status != 200 {
            return Timeline::Refused(status);
        }
        let Some(items) = v.as_array() else {
            return Timeline::Failed("the timeline is not a list".to_owned());
        };
        let last = items.len() < 100;
        events.extend(items.iter().cloned());
        if last {
            return Timeline::Read(events, false);
        }
    }
    Timeline::Read(events, true)
}
