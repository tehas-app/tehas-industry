//! Hand-made samples of GitHub's GraphQL answers about issues, shaped as
//! GitHub answers them, and the site that plays them back (slice 2's
//! `Player`): each request the adapter sends must be the next one the
//! recording holds, so a test pins the questions and their count too.
//! No account or host here is a real one; marks and markers are written
//! from slice 1's words, never by hand.

use std::sync::Arc;
use std::time::Instant;

use serde_json::json;
use tehas_ports::{Actor, At, Covers, PortName, Scope, Secret, SiteId, Token, TokenStore};

use super::super::issue_reads::{self, Items, Var};
use super::super::pools::GRAPHQL;
use super::super::replay::{Exchange, Heard, Player, Recording, Step};
use super::super::site::{GitHub, Options};
use super::super::tokens::Tokens;
use super::super::wire::Fault;
use super::{C, REPO, keyring};

pub(super) const OWNER: &str = "acme";
pub(super) const NAME: &str = "web";
pub(super) const WEB: &str = "https://github.com/acme/web";
pub(super) const T0: &str = "2026-01-01T00:00:00Z";
pub(super) const T1: &str = "2026-01-02T00:00:00Z";
pub(super) const T2: &str = "2026-01-03T00:00:00Z";

/// One request and its answer.
pub(super) fn step(body: String, answer: Heard) -> Step {
    Step::Asked(Exchange {
        method: "POST".to_owned(),
        path: GRAPHQL.to_owned(),
        body: Some(body),
        tag: None,
        bearer: None,
        answer,
    })
}

/// GitHub's answer with status 200 and `body`.
pub(super) fn ok(body: String) -> Heard {
    status(200, &body)
}

pub(super) fn status(status: u16, body: &str) -> Heard {
    Heard::Answer {
        status,
        headers: Vec::new(),
        body: body.to_owned(),
    }
}

pub(super) fn with_headers(status: u16, body: &str, headers: &[(&str, String)]) -> Heard {
    Heard::Answer {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        body: body.to_owned(),
    }
}

pub(super) fn fault(f: Fault) -> Heard {
    Heard::Fault(f)
}

/// The variables of a question of the project, of an item, with a cursor.
pub(super) fn vars(number: Option<u64>, cursor: Option<Option<&str>>) -> Vec<(&'static str, Var)> {
    let mut v = vec![
        ("owner", Var::Text(OWNER.to_owned())),
        ("name", Var::Text(NAME.to_owned())),
    ];
    if let Some(n) = number {
        v.push(("number", Var::Int(n)));
    }
    if let Some(c) = cursor {
        v.push(("cursor", c.map_or(Var::Null, |c| Var::Text(c.to_owned()))));
    }
    v
}

/// The variables of a question of several items, by their numbers.
pub(super) fn numbers(numbers: &[u64]) -> Vec<(String, Var)> {
    issue_reads::several_vars(OWNER, NAME, numbers)
}

pub(super) fn body<S: AsRef<str>>(doc: &str, vars: &[(S, Var)]) -> String {
    issue_reads::body(doc, vars)
}

/// A site of `REPO` that plays `steps` and sends nothing, with the
/// factory's token kept, so no mint is asked.
pub(super) fn played(steps: Vec<Step>) -> (Arc<GitHub>, Arc<Player>) {
    played_with(steps, |_| {})
}

/// The user id of the App's bot account on [`played_bot`]'s site.
pub(super) const BOT_ID: u64 = 4_200_001;

/// As [`played`], on a site that knows the App's bot account by
/// [`BOT_ID`], as a program gives it.
pub(super) fn played_bot(steps: Vec<Step>) -> (Arc<GitHub>, Arc<Player>) {
    played_with(steps, |o| o.bot = Some(BOT_ID))
}

/// As [`played`], with `options` changing the site's options last.
pub(super) fn played_with(
    steps: Vec<Step>,
    options: impl FnOnce(&mut Options),
) -> (Arc<GitHub>, Arc<Player>) {
    let change = options;
    let player = Arc::new(Player::new(Recording {
        fixture: "acme/web: hand-made issues".to_owned(),
        steps,
    }));
    let (keyring, _) = keyring();
    let tokens = Arc::new(Tokens::new());
    tokens.keep(
        &Covers::Site(SiteId::new(REPO)),
        Scope::Full,
        &Token::new(
            Secret::new("ghs_keptforthereplay"),
            At::new(net::now() + 3600),
        ),
    );
    let mut options = Options::new("industry-test", REPO, keyring);
    options.tokens = tokens;
    options.play = Some(Arc::clone(&player));
    change(&mut options);
    (GitHub::new(options).expect("a playing site"), player)
}

/// The tickets and blueprints handle of `site`, as the factory makes it:
/// the deadline is the site's own pass length, the one `site.tickets()`
/// gives it. A hand-written few seconds only measures how busy the machine
/// is while the player answers at once (#2361). A test about a deadline
/// takes `items_until` and names its own.
pub(super) fn items(site: &GitHub) -> Items {
    items_until(site, site.deadline())
}

pub(super) fn items_until(site: &GitHub, deadline: Instant) -> Items {
    let h = site
        .port(
            &Actor::Ours(Scope::Full),
            C,
            PortName::Tickets,
            false,
            deadline,
        )
        .expect("a handle");
    Items::new(h)
}

/// Every request played and none missed.
pub(super) fn all_played(player: &Player) {
    assert!(player.misses().is_empty(), "{:?}", player.misses());
    assert_eq!(player.left(), 0, "steps left unplayed");
}

/// `{"data":{"repository": repository}}`.
pub(super) fn data(repository: String) -> String {
    format!(r#"{{"data":{{"repository":{repository}}}}}"#)
}

/// The answer of a question of one item.
pub(super) fn one(node: String) -> String {
    data(format!(r#"{{"issueOrPullRequest":{node}}}"#))
}

/// A person's account, as GraphQL names one.
pub(super) fn user(login: &str, id: u64) -> String {
    json!({ "__typename": "User", "login": login, "databaseId": id }).to_string()
}

/// A bot's account, as GraphQL spells it: no `[bot]`.
pub(super) fn bot(login: &str, id: u64) -> String {
    json!({ "__typename": "Bot", "login": login, "databaseId": id }).to_string()
}

/// A pull request's node.
pub(super) fn pull(number: u64) -> String {
    json!({ "__typename": "PullRequest", "number": number, "repository": { "nameWithOwner": REPO } })
        .to_string()
}

/// A page's info.
pub(super) fn info(next: Option<&str>, previous: Option<&str>) -> String {
    json!({
        "hasNextPage": next.is_some(), "endCursor": next,
        "hasPreviousPage": previous.is_some(), "startCursor": previous,
    })
    .to_string()
}

/// An event of a timeline: `kind` its node, `fields` beside its time and
/// actor, as JSON object members.
pub(super) fn event(kind: &str, at: &str, actor: Option<&str>, fields: &str) -> String {
    let actor = actor.unwrap_or("null");
    let sep = if fields.is_empty() { "" } else { "," };
    format!(r#"{{"__typename":"{kind}","createdAt":"{at}","actor":{actor}{sep}{fields}}}"#)
}

/// A label event's fields.
pub(super) fn label(id: &str, name: &str) -> String {
    format!(r#""label":{}"#, json!({ "id": id, "name": name }))
}

/// A comment of issue `on`.
#[derive(Clone)]
pub(super) struct Note {
    pub(super) id: u64,
    pub(super) on: u64,
    pub(super) body: String,
    pub(super) author: String,
    pub(super) edited: Option<(String, Option<String>)>,
}

impl Note {
    pub(super) fn new(id: u64, on: u64, body: &str) -> Note {
        Note {
            id,
            on,
            body: body.to_owned(),
            author: user("someone", 7),
            edited: None,
        }
    }

    pub(super) fn json(&self) -> String {
        let (at, editor) = match &self.edited {
            None => ("null".to_owned(), "null".to_owned()),
            Some((at, who)) => (
                format!("\"{at}\""),
                who.clone().unwrap_or_else(|| "null".to_owned()),
            ),
        };
        format!(
            r#"{{"databaseId":{id},"url":"{WEB}/issues/{on}#issuecomment-{id}","body":{body},"createdAt":"{T0}","lastEditedAt":{at},"author":{author},"editor":{editor},"issue":{{"number":{on}}}}}"#,
            id = self.id,
            on = self.on,
            body = json!(self.body),
            author = self.author,
        )
    }
}

/// A page of comments.
pub(super) fn notes_page(total: u64, notes: &[Note], info: String) -> String {
    let nodes: Vec<String> = notes.iter().map(Note::json).collect();
    format!(
        r#""comments":{{"totalCount":{total},"pageInfo":{info},"nodes":[{}]}}"#,
        nodes.join(",")
    )
}

/// An issue of the project as GitHub answers it, with every field any
/// question of this adapter asks: a question reads the fields it asked.
#[derive(Clone)]
pub(super) struct Issue {
    pub(super) number: u64,
    pub(super) repo: String,
    pub(super) title: String,
    pub(super) body: String,
    pub(super) state: &'static str,
    pub(super) reason: Option<&'static str>,
    pub(super) closed_at: Option<&'static str>,
    pub(super) updated: &'static str,
    pub(super) labels: Vec<(String, String)>,
    pub(super) milestone: Option<(u64, &'static str)>,
    pub(super) parent: Option<u64>,
    pub(super) author: String,
    pub(super) editor: Option<(String, Option<String>)>,
    pub(super) assignees: Vec<String>,
    pub(super) parts: Vec<(u64, &'static str)>,
    pub(super) parts_total: Option<u64>,
    pub(super) blockers: Vec<(u64, &'static str)>,
    pub(super) closes: Vec<String>,
    pub(super) mentions: Vec<u64>,
    /// The cursor of the mentions' next page, when there is one.
    pub(super) mentions_next: Option<&'static str>,
    pub(super) events: Vec<String>,
    pub(super) events_info: String,
    /// The comments page as JSON members, `"comments":{..}`.
    pub(super) comments: String,
    pub(super) kind: Option<&'static str>,
}

impl Issue {
    pub(super) fn new(number: u64) -> Issue {
        Issue {
            number,
            repo: REPO.to_owned(),
            title: format!("Ticket {number}"),
            body: "What to build.".to_owned(),
            state: "OPEN",
            reason: None,
            closed_at: None,
            updated: T1,
            labels: Vec::new(),
            milestone: None,
            parent: None,
            author: user("filer", 11),
            editor: None,
            assignees: Vec::new(),
            parts: Vec::new(),
            parts_total: None,
            blockers: Vec::new(),
            closes: Vec::new(),
            mentions: Vec::new(),
            mentions_next: None,
            events: Vec::new(),
            events_info: info(None, None),
            comments: notes_page(0, &[], info(None, None)),
            kind: None,
        }
    }

    pub(super) fn closed(mut self, reason: &'static str, closes: Vec<String>) -> Issue {
        self.state = "CLOSED";
        self.reason = Some(reason);
        self.closed_at = Some(T2);
        self.closes = closes;
        self
    }

    pub(super) fn json(&self) -> String {
        let named = |items: &[(u64, &str)], total: Option<u64>| {
            let nodes: Vec<String> = items
                .iter()
                .map(|(n, s)| {
                    json!({ "number": n, "state": s, "repository": { "nameWithOwner": REPO } })
                        .to_string()
                })
                .collect();
            let total = total.unwrap_or(items.len() as u64);
            format!(r#"{{"totalCount":{total},"nodes":[{}]}}"#, nodes.join(","))
        };
        let labels: Vec<String> = self
            .labels
            .iter()
            .map(|(id, name)| json!({ "id": id, "name": name }).to_string())
            .collect();
        let mentions: Vec<String> = self
            .mentions
            .iter()
            .map(|n| {
                format!(
                    r#"{{"__typename":"CrossReferencedEvent","source":{}}}"#,
                    pull(*n)
                )
            })
            .collect();
        let (edited, editor) = match &self.editor {
            None => ("null".to_owned(), "null".to_owned()),
            Some((at, who)) => (
                format!("\"{at}\""),
                who.clone().unwrap_or_else(|| "null".to_owned()),
            ),
        };
        let opt = |v: Option<&str>| v.map_or("null".to_owned(), |s| format!("\"{s}\""));
        format!(
            r#"{{"__typename":"Issue","number":{number},"repository":{{"nameWithOwner":"{repo}"}},"title":{title},"body":{body},"state":"{state}","stateReason":{reason},"url":"{WEB}/issues/{number}","createdAt":"{T0}","updatedAt":"{updated}","closedAt":{closed},"lastEditedAt":{edited},"authorAssociation":"MEMBER","author":{author},"editor":{editor},"issueType":{kind},"milestone":{milestone},"parent":{parent},"labels":{{"totalCount":{nlabels},"nodes":[{labels}]}},"assignees":{{"totalCount":{nassign},"nodes":[{assignees}]}},"closes":{{"nodes":[{closes}]}},"blockedBy":{blockers},"subIssues":{parts},"mentions":{{"pageInfo":{minfo},"nodes":[{mentions}]}},"events":{{"pageInfo":{einfo},"nodes":[{events}]}},{comments}}}"#,
            number = self.number,
            repo = self.repo,
            title = json!(self.title),
            body = json!(self.body),
            state = self.state,
            reason = opt(self.reason),
            updated = self.updated,
            closed = opt(self.closed_at),
            author = self.author,
            kind = self
                .kind
                .map_or("null".to_owned(), |k| json!({ "name": k }).to_string()),
            milestone = self.milestone.map_or("null".to_owned(), |(n, t)| {
                json!({ "number": n, "title": t, "state": "OPEN", "dueOn": T2 }).to_string()
            }),
            parent = self.parent.map_or("null".to_owned(), |n| {
                json!({ "number": n, "repository": { "nameWithOwner": REPO } }).to_string()
            }),
            nlabels = labels.len(),
            labels = labels.join(","),
            nassign = self.assignees.len(),
            assignees = self.assignees.join(","),
            closes = self.closes.join(","),
            blockers = named(&self.blockers, None),
            parts = named(&self.parts, self.parts_total),
            mentions = mentions.join(","),
            minfo = info(self.mentions_next, None),
            einfo = self.events_info,
            events = self.events.join(","),
            comments = self.comments,
        )
    }

    /// Its JSON as a question that nests the pull requests closing it
    /// answers it: the repository's id beside its name, and `closers`
    /// those pull requests (`super::board::closer_of`).
    pub(super) fn json_with_closers(&self, closers: &[String]) -> String {
        let named = format!(r#""repository":{{"nameWithOwner":"{}"}}"#, self.repo);
        let with_id = format!(
            r#""repository":{{"nameWithOwner":"{}","databaseId":4242}}"#,
            self.repo
        );
        super::board::with(
            &self.json().replacen(&named, &with_id, 1),
            &format!(
                r#""closers":{{"totalCount":{},"nodes":[{}]}}"#,
                closers.len(),
                closers.join(",")
            ),
        )
    }
}

/// The question `closed_since` asks of the closed issues since `since`,
/// after `after`.
pub(super) fn closed_since_ask(since: tehas_ports::At, after: Option<&str>) -> String {
    let which = super::super::board::Which::ClosedSince(super::super::board::stamp(since).unwrap());
    let vars = vec![
        ("owner", Var::Text(OWNER.to_owned())),
        ("name", Var::Text(NAME.to_owned())),
        (
            "after",
            after.map_or(Var::Null, |a| Var::Text(a.to_owned())),
        ),
        (
            "since",
            Var::Text(super::super::board::stamp(since).unwrap()),
        ),
    ];
    body(
        &super::super::board::list_question(&which, &super::super::tickets::closed_fields(), false),
        &vars,
    )
}

/// One page of `closed_since`'s list: each issue with its closers.
pub(super) fn closed_page(issues: &[(&Issue, Vec<String>)]) -> String {
    let nodes: Vec<String> = issues
        .iter()
        .map(|(i, closers)| i.json_with_closers(closers))
        .collect();
    let keys: Vec<String> = issues
        .iter()
        .map(|(i, _)| super::board::key_node(i, None))
        .collect();
    super::board::list_page(issues.len() as u64, None, &nodes, &keys)
}
