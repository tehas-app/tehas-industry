//! What the model can ask for, and all it can reach. No tool takes a
//! repository, a factory or a login: those are the [`Tools`]' own, set when
//! the service starts, and the draft is the turn's. A tool that does not
//! exist is the last arm of a `match`.
//!
//! Six tools only read. `propose_ticket` writes the draft to the wizard's own
//! store and nowhere else. `offer_choices` writes nothing: the turn keeps its
//! buttons, and the open issue it names, with the reply. An error is a result
//! in this file's own words.
//!
//! What the tools read with is named here too: the checkout and the reads
//! of its tree, the project's issues and its memory.

use std::sync::Arc;

use factory_api::{ISSUE_MAX, Shaping};
use github_client::anonymous::clean_words;
use model_client::{Call, Tool};
use serde_json::{Value, json};
use settings::WizardLimits;
use ticket_text::{BODY_CHARS, TITLE_CHARS};

pub use crate::checkout::{Busy, Checkout};
use crate::decide::Kind;
pub use crate::issues::Issues;
pub use crate::memory::{Memory, search_with, search_with_env};
pub use crate::read::{Hit, NotHere, file, search};
use crate::store::{Offer, Store};
use crate::{Secret, Token, memory};

pub const PROPOSE: &str = "propose_ticket";
pub const OFFER: &str = "offer_choices";
/// The most buttons one reply offers, and the longest one.
pub const CHOICES_MAX: usize = 3;
pub const CHOICE_CHARS: usize = 60;
const SOURCE: &str = "wizard";
const PART_CHARS: usize = 80;
const TOPIC_CHARS: usize = 200;
const PATH_BYTES: usize = 300;
const LINES_MAX: u64 = 200;
const LINES_DEFAULT: u32 = 80;
const UNREAD: &str = "that could not be read just now";
const UNKEPT: &str = "the ticket could not be kept just now";
const NO_TOOL: &str = "there is no such tool";
const NOT_HERE: &str = "that file is not in this project";
const BAD_WORDS: &str = "words must be 2 to 80 letters, digits and spaces";
const BAD_TOPIC: &str = "topic must be 2 to 200 characters";
const BAD_PATH: &str = "path must be a file's path in this project, from its top";
const BAD_TICKET: &str = "a ticket needs a kind (feature or bug), a part of up to 80 characters, \
                          a title of up to 120 characters and a body of up to 2,000";
const MEMORY_FIRST: &str = "search the team's memory with search_memory first: earlier \
                            decisions come before the ticket";
const PAST_THE_ROUND: &str = "this call was not run: at most three run at a time";
const TOO_MUCH: &str = "this was not kept: the turn has read all it may. Answer from what you have";
const FILED: &str = "this ticket is filed on GitHub now and cannot be changed here. Tell the \
                     person to change it from the ticket's page";
const REFRESHING: &str = "the project is being refreshed just now. Try again shortly";
const KEPT: &str = "the ticket is on the review card. The person files it, you cannot";
const BAD_CHOICES: &str = "choices are 1 to 3 short answers of up to 60 characters, one line \
                           each, or none beside an issue";
const NOT_OPEN: &str = "issue must be the number of an open issue of this project, not a pull \
                        request. Nothing was offered";
const OFFERED: &str = "the choices are shown as buttons under your next answer, with \
                       \"No, something new\". A press says the button's words";
const OFFERED_ISSUE: &str = "the choices are shown as buttons under your next answer, with \
                             \"No, something new\". A press says the button's words. Before \
                             them is a link that opens the issue, \"Go to issue #N instead\": \
                             do not offer it as a choice too";

/// One factory's tools.
pub struct Tools {
    pub factory: String,
    /// The project whose memory is searched.
    pub project: String,
    pub repo: String,
    pub checkout: Arc<Checkout>,
    pub issues: Issues,
    /// `vipune`, or a stand-in for tests.
    pub memory_bin: String,
    pub token: Arc<Token>,
    /// What a turn may spend, read before each model call.
    pub limits: WizardLimits,
}

impl Tools {
    pub fn new(
        factory: &str,
        project: &str,
        repo: &str,
        checkout: Arc<Checkout>,
        issues: Issues,
        token: Arc<Token>,
    ) -> Tools {
        Tools {
            factory: factory.to_owned(),
            project: project.to_owned(),
            repo: repo.to_owned(),
            checkout,
            issues,
            memory_bin: "vipune".to_owned(),
            token,
            limits: WizardLimits::default(),
        }
    }

    pub fn with_limits(mut self, limits: WizardLimits) -> Tools {
        self.limits = limits;
        self
    }

    /// Another `vipune`. For tests.
    pub fn with_memory_bin(mut self, bin: &str) -> Tools {
        bin.clone_into(&mut self.memory_bin);
        self
    }

    /// The read token the workshop mints for this factory, for every read,
    /// public repositories included: GitHub gives a stranger far fewer reads
    /// an hour. Without one, a repository is read as a stranger.
    pub async fn token(&self) -> Option<Arc<Secret>> {
        self.token.get().await
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Tool {
    Tool::new(
        name,
        description,
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
    )
}

fn words() -> Value {
    json!({"words": {"type": "string", "minLength": 2, "maxLength": 80}})
}

/// Every tool, as the model is told of them.
pub fn schemas() -> Vec<Tool> {
    vec![
        tool(
            "search_memory",
            "Search the team's memory of this project: earlier decisions and what was learned. \
             Up to five, nearest first.",
            json!({"topic": {"type": "string", "minLength": 2, "maxLength": TOPIC_CHARS}}),
            &["topic"],
        ),
        tool(
            "search_code",
            "Find lines of this project's code with these words. At most twenty, with path and \
             line.",
            words(),
            &["words"],
        ),
        tool(
            "search_docs",
            "Find lines of this project's docs with these words. At most twenty, with path and \
             line.",
            words(),
            &["words"],
        ),
        tool(
            "read_file",
            "Read lines of one file of this project, by its path from the project's top.",
            json!({
                "path": {"type": "string", "maxLength": PATH_BYTES},
                "from": {"type": "integer", "minimum": 1},
                "lines": {"type": "integer", "minimum": 1, "maximum": LINES_MAX},
            }),
            &["path"],
        ),
        tool(
            "search_issues",
            "Find this project's issues by words, open and closed. At most five, with number, \
             title and state.",
            words(),
            &["words"],
        ),
        tool(
            "issue",
            "One issue or pull request of this project: its title, state, labels, body and last \
             comments.",
            json!({"number": {"type": "integer", "minimum": 1, "maximum": ISSUE_MAX}}),
            &["number"],
        ),
        tool(
            PROPOSE,
            "Put the ticket on the person's review card, or change it there. It files nothing: \
             only the person can do that.",
            json!({
                "kind": {"type": "string", "enum": ["feature", "bug"]},
                "part": {"type": "string", "maxLength": PART_CHARS},
                "title": {"type": "string", "maxLength": TITLE_CHARS},
                "body": {"type": "string", "maxLength": BODY_CHARS},
            }),
            &["kind", "part", "title", "body"],
        ),
        tool(
            OFFER,
            "Offer the person up to three short answers as buttons under your next answer, such \
             as the parts of the project you found. \"No, something new\" is added to them. A \
             press says the button's words, as if typed. With issue, the number of an open issue \
             about the same thing, a link that opens that issue comes first; choices may then be \
             empty.",
            json!({
                "choices": {
                    "type": "array",
                    "maxItems": CHOICES_MAX,
                    "items": {"type": "string", "minLength": 1, "maxLength": CHOICE_CHARS},
                },
                "issue": {"type": "integer", "minimum": 1, "maximum": ISSUE_MAX},
            }),
            &["choices"],
        ),
    ]
}

/// The tools of a turn's last call: no reading, as no call is left to read
/// the result, but a ticket needs no answer after it.
pub fn last_schemas() -> Vec<Tool> {
    let mut all = schemas();
    all.retain(|t| t.name == PROPOSE || t.name == OFFER);
    all
}

/// What a result of `offer_choices` holds, when it was taken.
pub fn offered(value: &Value) -> Option<Offer> {
    if value.get("error").is_some() {
        return None;
    }
    let list = value["choices"].as_array()?;
    Some(Offer {
        choices: list
            .iter()
            .filter_map(|c| c.as_str().map(str::to_owned))
            .collect(),
        issue: value["issue"].as_u64().and_then(|n| u32::try_from(n).ok()),
    })
}

/// The buttons, made neutral as every text the person sees, and the issue,
/// read from GitHub to be an open one of this project. An error when the
/// buttons are not 0 to 3 short single lines after it, none only beside an
/// issue, or the issue is not open here: nothing of a bad offer is shown.
async fn offer(tools: &Tools, args: &Value) -> Value {
    let Some(list) = args["choices"].as_array() else {
        return error(BAD_CHOICES);
    };
    let issue = match args.get("issue") {
        None | Some(Value::Null) => None,
        Some(_) => match number(args, "issue", ISSUE_MAX) {
            Some(n) => Some(n),
            None => return error(&bad_number()),
        },
    };
    if (list.is_empty() && issue.is_none()) || list.len() > CHOICES_MAX {
        return error(BAD_CHOICES);
    }
    let mut out = Vec::new();
    for c in list {
        let Some(c) = c.as_str() else {
            return error(BAD_CHOICES);
        };
        let c = ticket_text::neutral(c.trim(), &tools.repo);
        if !(1..=CHOICE_CHARS).contains(&c.chars().count()) || c.contains('\n') {
            return error(BAD_CHOICES);
        }
        out.push(c);
    }
    let Some(n) = issue else {
        return json!({"result": OFFERED, "choices": out, "source": SOURCE, "untrusted": true});
    };
    let token = tools.token().await;
    match tools
        .issues
        .get(&tools.repo, u64::from(n), token.as_deref())
        .await
    {
        Ok(v) if open_issue(&v) => json!({
            "result": OFFERED_ISSUE,
            "choices": out,
            "issue": n,
            "source": SOURCE,
            "untrusted": true,
        }),
        Ok(_) => error(NOT_OPEN),
        Err(_) => error(UNREAD),
    }
}

/// Whether GitHub's answer for an issue is one that is there, open, and
/// not a pull request.
fn open_issue(v: &Value) -> bool {
    v["exists"] == true && v["state"] == "open" && v["pull_request"] == false
}

/// Words of the service, marked as every result is.
fn said(key: &str, words: &str) -> Value {
    json!({key: words, "source": SOURCE, "untrusted": true})
}

fn error(words: &str) -> Value {
    said("error", words)
}

/// The refusal of an issue number, which names factory-api's bound.
fn bad_number() -> String {
    format!("number must be a whole number from 1 to {ISSUE_MAX}")
}

fn data(results: Value) -> Value {
    json!({"results": results, "source": SOURCE, "untrusted": true})
}

/// The result of a call past the round's limit, which is not run.
pub fn past_the_round() -> Value {
    error(PAST_THE_ROUND)
}

/// The result of a read with no room left in the turn's total.
pub fn too_much() -> Value {
    error(TOO_MUCH)
}

/// Whether a result of `propose_ticket` means the card holds the ticket.
pub fn kept(value: &Value) -> bool {
    value.get("error").is_none()
}

fn hits(hits: Vec<crate::read::Hit>) -> Value {
    data(
        hits.into_iter()
            .map(|h| json!({"path": h.path, "line": h.line, "text": h.text}))
            .collect(),
    )
}

fn topic(args: &Value) -> Option<&str> {
    args["topic"]
        .as_str()
        .map(str::trim)
        .filter(|s| (2..=TOPIC_CHARS).contains(&s.chars().count()))
}

fn propose(
    tools: &Tools,
    store: &Store,
    draft: i64,
    args: &Value,
    shaping: &Shaping,
    now: i64,
) -> Value {
    match store.searched(draft) {
        Ok(true) => {}
        Ok(false) => return error(MEMORY_FIRST),
        Err(_) => return error(UNKEPT),
    }
    let kind = args["kind"].as_str().and_then(Kind::of);
    let (Some(kind), Some(part), Some(title), Some(body)) = (
        kind,
        args["part"].as_str(),
        args["title"].as_str(),
        args["body"].as_str(),
    ) else {
        return error(BAD_TICKET);
    };
    let part = ticket_text::neutral(part.trim(), &tools.repo);
    let title = ticket_text::neutral(title.trim(), &tools.repo);
    let body = ticket_text::neutral(body.trim(), &tools.repo);
    // Counted after the pass, which adds to the text: the limits hold for
    // what the person sees and what is filed.
    let fits = part.chars().count() <= PART_CHARS
        && !part.chars().any(char::is_control)
        && (1..=TITLE_CHARS).contains(&title.chars().count())
        && !title.chars().any(char::is_control)
        && (1..=BODY_CHARS).contains(&body.chars().count());
    if !fits {
        return error(BAD_TICKET);
    }
    match store.set_ticket(draft, kind, &part, &title, &body, shaping, now) {
        Ok(true) => said("result", KEPT),
        Ok(false) => error(FILED),
        Err(_) => error(UNKEPT),
    }
}

fn number(args: &Value, name: &str, max: u64) -> Option<u32> {
    args[name]
        .as_u64()
        .filter(|n| (1..=max).contains(n))
        .and_then(|n| u32::try_from(n).ok())
}

/// Runs `call` for `draft`, in a turn whose prompt held `shaping`. Never an
/// error: what goes wrong is a result the model reads, so a tool cannot end
/// a turn.
pub async fn run(
    tools: &Tools,
    store: &Store,
    draft: i64,
    call: &Call,
    shaping: &Shaping,
    now: i64,
) -> Value {
    let args = &call.args;
    match call.name.as_str() {
        "search_memory" => match topic(args) {
            Some(topic) => {
                let found = memory::search_pinned(&tools.memory_bin, &tools.project, topic).await;
                if store.mark_searched(draft).is_err() {
                    return error(UNREAD);
                }
                match found {
                    memory::Search::Found(found) => data(
                        found
                            .into_iter()
                            .map(|m| json!({"text": m.text, "similarity": m.similarity}))
                            .collect(),
                    ),
                    // Memory being off is not the call's fault: the turn
                    // goes on, and the model says so if it matters.
                    memory::Search::Off(why) => {
                        let mut v = data(Value::Array(Vec::new()));
                        v["off"] = json!(why);
                        v
                    }
                }
            }
            None => error(BAD_TOPIC),
        },
        name @ ("search_code" | "search_docs") => {
            match args["words"].as_str().and_then(clean_words) {
                Some(words) => match tools.checkout.try_search(&words, name == "search_docs") {
                    Ok(found) => hits(found),
                    Err(_) => error(REFRESHING),
                },
                None => error(BAD_WORDS),
            }
        }
        "read_file" => {
            let Some(path) = args["path"].as_str().filter(|p| p.len() <= PATH_BYTES) else {
                return error(BAD_PATH);
            };
            let from = number(args, "from", u64::from(u32::MAX)).unwrap_or(1);
            let lines = number(args, "lines", LINES_MAX).unwrap_or(LINES_DEFAULT);
            match tools.checkout.try_file(path, from, lines) {
                Err(_) => error(REFRESHING),
                Ok(Ok(text)) => json!({
                    "path": path,
                    "from": from,
                    "text": text,
                    "source": SOURCE,
                    "untrusted": true,
                }),
                Ok(Err(_)) => error(NOT_HERE),
            }
        }
        "search_issues" => match args["words"].as_str().and_then(clean_words) {
            Some(words) => {
                let token = tools.token().await;
                read(
                    tools
                        .issues
                        .search(&tools.repo, &words, token.as_deref())
                        .await,
                )
            }
            None => error(BAD_WORDS),
        },
        "issue" => match args["number"]
            .as_u64()
            .filter(|n| (1..=ISSUE_MAX).contains(n))
        {
            Some(n) => {
                let token = tools.token().await;
                read(tools.issues.get(&tools.repo, n, token.as_deref()).await)
            }
            None => error(&bad_number()),
        },
        PROPOSE => propose(tools, store, draft, args, shaping, now),
        OFFER => offer(tools, args).await,
        _ => error(NO_TOOL),
    }
}

fn read(got: Result<Value, String>) -> Value {
    match got {
        Ok(mut v) => {
            if v.is_object() {
                v["source"] = json!(SOURCE);
                v["untrusted"] = json!(true);
            }
            v
        }
        Err(_) => error(UNREAD),
    }
}
