//! The progress line at the top of the ticket page (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "The progress line"): where the
//! ticket is in the factory, and while the factory works on it, how far that
//! work has got.
//!
//! Pure (AGENTS.md rule 4): the server reads the ticket's state, the queue,
//! the factory's `tehas status --json` and `tehas history --json --issue N`
//! through the gate, and GitHub, and this works out the stages and the box
//! from them. Times are handed on as moments and lengths, and the page says
//! them against its own clock, so nothing here reads one.
//!
//! What the factory does not report is left out, never guessed (AGENTS.md
//! rule 2): no rounds without a round, no tick row without a step count, no
//! step words for a step that is not in [`STEPS`].

use factory_api::{Cycle, CycleKind, Planning, Running};
use port_site::entry::item_of_page;
use queue::ticket::Ticket;
use serde::Serialize;
use tehas_ports::{ChangeDigest, ChangeState, Item};

/// The stages, left to right: the factory dashboard's, with its Building
/// named Production. The key is the stage's colour on the page.
pub const STAGES: [(&str, &str); 6] = [
    ("idea", "Idea"),
    ("line", "In line"),
    ("plan", "Blueprint"),
    ("prod", "Production"),
    ("review", "Review"),
    ("ship", "Shipped"),
];

const IDEA: usize = 0;
const LINE: usize = 1;
const PLAN: usize = 2;
const PROD: usize = 3;
const REVIEW: usize = 4;
const SHIP: usize = 5;

/// How many tickets ahead the box names; the rest are counted.
const AHEAD_NAMED: usize = 5;

/// The driver's steps in plain words, as a person reads them after "while":
/// the one table of them, so the page never shows tehas's names. A step
/// that is not here gets no words of its own.
const STEPS: [(&str, &str); 13] = [
    ("explore", "reading the code"),
    ("plan", "drawing the blueprint"),
    ("branch", "making a branch"),
    ("develop", "writing the change"),
    ("adversarial", "trying to break the change"),
    ("commit-pr", "opening the pull request"),
    ("lens-review", "reviewing through lenses"),
    ("lens-fix", "fixing review findings"),
    ("step-back", "stepping back to look again"),
    ("handoff", "handing over"),
    ("ci", "waiting on the checks"),
    ("merged", "finishing after the merge"),
    ("review", "reviewing the change"),
];

/// What a box says of a step it has no words for.
const AT_WORK: &str = "At work";

/// `step` in plain words, or None when the table has none.
pub fn doing(step: &str) -> Option<&'static str> {
    STEPS.iter().find(|(s, _)| *s == step).map(|(_, w)| *w)
}

fn capital(words: &str) -> String {
    let mut c = words.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// `n` as a place: 1st, 2nd, 3rd, 4th, 11th, 21st.
pub fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// The ticket's place in the workshop's queue order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// From 1.
    pub at: usize,
    /// The tickets ahead of it, first first.
    pub ahead: Vec<u64>,
}

/// The ticket's pull request: a change that closes it, as the board read
/// it, or one the factory's history names, by its number and address
/// alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change<'a> {
    Read(&'a ChangeDigest),
    Named { number: u64, url: &'a str },
}

impl Change<'_> {
    pub fn number(&self) -> u64 {
        match self {
            Change::Read(c) => c.no.get(),
            Change::Named { number, .. } => *number,
        }
    }

    pub fn url(&self) -> &str {
        match self {
            Change::Read(c) => c.link.as_str(),
            Change::Named { url, .. } => url,
        }
    }

    /// Who merged it, if the site says, and when, in Unix seconds: None
    /// while it is not known to be merged.
    fn merged(&self) -> Option<(Option<&str>, i64)> {
        match self {
            Change::Read(c) => match &c.state {
                ChangeState::Merged { at, by, .. } => {
                    Some((by.as_ref().map(|a| a.login.as_str()), at.secs()))
                }
                _ => None,
            },
            Change::Named { .. } => None,
        }
    }
}

/// What the line is drawn from. Each `Option` is none when it was not read
/// or is not known.
pub struct Facts<'a> {
    pub now: &'a Ticket,
    /// Done because it shipped: `tehas:shipped`, or a merged pull request
    /// that closed it. A done ticket that did not ship was closed without.
    pub shipped: bool,
    /// Who closed it and when, Unix seconds.
    pub closed_by: Option<&'a str>,
    pub closed_at: Option<i64>,
    /// `tehas:plan` is on it: what tells a planning question from a
    /// production one when the history was not read.
    pub planning_labels: bool,
    pub place: Option<&'a Place>,
    /// The epic it is a part of, and its place among the parts.
    pub epic: Option<(u64, usize)>,
    /// Its running cycle and its planning turn, from `tehas status --json`.
    pub run: Option<&'a Running>,
    pub turn: Option<&'a Planning>,
    /// The status was read but its planning turns were not: `turn` is then
    /// none because nothing could be said, not because no turn runs.
    pub turns_unread: bool,
    /// The factory could not list all of its running cycles: `run` is then
    /// none though it may run.
    pub runs_unread: bool,
    /// The line lacks what the factory was not asked for: there was no place
    /// for the read.
    pub not_asked: bool,
    /// Its lines of `tehas history --json --issue N`, oldest first.
    pub history: Option<&'a [Cycle]>,
    pub pr: Option<Change<'a>>,
    pub milestone: Option<&'a str>,
    /// Tokens the gateway counted for it, input and output together.
    pub tokens: Option<u64>,
}

/// How a stage is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    /// Not reached: greyed.
    Todo,
    /// Done: a tick.
    Done,
    /// Current.
    Now,
    /// The run stopped here: red, never ticked.
    Stop,
    /// Current, paused on a person: the review colour.
    Wait,
    /// The ticket was closed here without shipping: greyed.
    End,
}

/// The short fact under a stage. `ago` and `at` are Unix seconds the page
/// says as "1 h ago" after the text, or as a time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Fact {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ago: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

fn fact(text: impl Into<String>) -> Fact {
    Fact {
        text: text.into(),
        ..Fact::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Stage {
    pub key: &'static str,
    pub name: String,
    pub mark: Mark,
    pub fact: Fact,
}

/// One piece of a row of the box. Times are moments (`since`) the page
/// counts up from, or lengths (`took`); none is a wait.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Part {
    /// What the box is about, in bold.
    What {
        text: String,
    },
    Text {
        text: String,
    },
    /// `pre`, the value in bold, `post`.
    Value {
        pre: String,
        value: String,
        post: String,
    },
    /// A link out, to GitHub.
    Link {
        pre: String,
        text: String,
        href: String,
        post: String,
    },
    /// Tickets of this factory, each a link to its page, and how many more
    /// there are.
    Issues {
        pre: String,
        issues: Vec<u64>,
        more: usize,
    },
    /// How long since `at`, which the page keeps counting.
    Since {
        pre: String,
        at: i64,
    },
    /// A length of factory work.
    Took {
        pre: String,
        seconds: i64,
    },
    /// "round 2 of 3", with a segment per round when the limit is known.
    Round {
        at: u32,
        limit: Option<u32>,
        stopped: bool,
    },
    Tokens {
        count: u64,
    },
}

fn what(text: impl Into<String>) -> Part {
    Part::What { text: text.into() }
}

fn text(t: impl Into<String>) -> Part {
    Part::Text { text: t.into() }
}

fn value(pre: &str, v: impl Into<String>, post: &str) -> Part {
    Part::Value {
        pre: pre.to_owned(),
        value: v.into(),
        post: post.to_owned(),
    }
}

/// The step row: the step the run is on of how many, one tick each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Ticks {
    pub at: u32,
    pub total: u32,
}

/// The box under the current stage, in its colour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Detail {
    /// The stage it points to; none for a ticket on no stage yet.
    pub at: Option<usize>,
    /// A stage's key, or `stop`, or `idle`.
    pub tone: &'static str,
    /// Waits on a person: the first part in the review colour.
    pub ask: bool,
    pub rows: Vec<Vec<Part>>,
    pub ticks: Option<Ticks>,
}

impl Detail {
    fn on(at: usize, rows: Vec<Vec<Part>>) -> Self {
        Detail {
            at: Some(at),
            tone: STAGES[at].0,
            ask: false,
            rows,
            ticks: None,
        }
    }

    fn asking(at: usize, tone: &'static str, rows: Vec<Vec<Part>>) -> Self {
        Detail {
            tone,
            ask: true,
            ..Detail::on(at, rows)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub stages: Vec<Stage>,
    pub detail: Detail,
}

fn seconds(t: Option<chrono::DateTime<chrono::Utc>>) -> Option<i64> {
    t.map(|t| t.timestamp())
}

/// What the history says, when it was read.
struct Past<'a> {
    lines: &'a [Cycle],
}

impl Past<'_> {
    fn of(&self, kind: CycleKind) -> impl Iterator<Item = &Cycle> {
        self.lines.iter().filter(move |c| c.kind == kind)
    }

    /// The last cycle or planning turn. A line of a kind industry does not
    /// know says nothing of where the ticket stands.
    fn last(&self) -> Option<&Cycle> {
        self.lines
            .iter()
            .rev()
            .find(|c| matches!(c.kind, CycleKind::Work | CycleKind::Plan))
    }

    fn last_of(&self, kind: CycleKind) -> Option<&Cycle> {
        self.of(kind).last()
    }

    /// The factory's time on lines of `kind`: each line's start to its end.
    /// None when no line has both.
    fn took(&self, kind: CycleKind) -> Option<i64> {
        let spans: Vec<i64> = self
            .of(kind)
            .filter_map(|c| Some(seconds(c.ended)? - seconds(c.started)?))
            .filter(|s| *s >= 0)
            .collect();
        (!spans.is_empty()).then(|| spans.iter().sum())
    }
}

/// The parts of the line that depend only on what was read, not on where the
/// ticket stands.
struct Read<'a> {
    f: &'a Facts<'a>,
    past: Option<Past<'a>>,
}

impl Read<'_> {
    /// Planning, done: how many turns, or "skipped" when the history says
    /// it had none.
    fn planned(&self) -> Fact {
        match &self.past {
            Some(p) => match p.of(CycleKind::Plan).count() {
                0 => fact("skipped"),
                1 => fact("1 turn"),
                n => fact(format!("{n} turns")),
            },
            None => Fact::default(),
        }
    }

    /// Production, done: how many steps its last cycle had.
    fn produced(&self) -> Fact {
        self.past
            .as_ref()
            .and_then(|p| p.last_of(CycleKind::Work))
            .and_then(|c| c.step_total)
            .map_or_else(Fact::default, |n| fact(format!("{n} steps")))
    }

    /// The stage's fact when it is done.
    fn done_fact(&self, i: usize) -> Fact {
        match i {
            PLAN => self.planned(),
            PROD => self.produced(),
            REVIEW => fact("merged"),
            _ => Fact::default(),
        }
    }

    /// Every stage before `at` done, `at` drawn `mark` with `fact`, the rest
    /// greyed.
    fn stages(&self, at: usize, mark: Mark, current: Fact) -> Vec<Stage> {
        STAGES
            .iter()
            .enumerate()
            .map(|(i, (key, name))| {
                let (m, f) = if i == at {
                    (mark, current.clone())
                } else if i < at {
                    (Mark::Done, self.done_fact(i))
                } else {
                    (Mark::Todo, Fact::default())
                };
                let name = if m == Mark::Stop {
                    format!("{name} · stopped")
                } else {
                    (*name).to_owned()
                };
                Stage {
                    key,
                    name,
                    mark: m,
                    fact: f,
                }
            })
            .collect()
    }

    /// Whether a question is the plan's: the last line is a planning turn,
    /// or, with none read, a plan label is on it.
    fn in_planning(&self) -> bool {
        match self.past.as_ref().and_then(Past::last) {
            Some(c) => c.kind == CycleKind::Plan,
            None => self.f.planning_labels,
        }
    }

    fn last_turn(&self) -> Fact {
        self.past
            .as_ref()
            .and_then(|p| p.last_of(CycleKind::Plan))
            .and_then(|c| c.turn)
            .map_or_else(Fact::default, |t| fact(format!("turn {t}")))
    }
}

fn pr_link(pr: &Change<'_>, pre: &str, post: &str) -> Part {
    Part::Link {
        pre: pre.to_owned(),
        text: format!("#{}", pr.number()),
        href: pr.url().to_owned(),
        post: post.to_owned(),
    }
}

/// What the box says last where the factory was not asked.
const NOT_ASKED: &str =
    "There is no place to read the factory just now, so what it did last may be missing here.";

/// The line for `f`: its stages and its box.
pub fn line(f: &Facts<'_>) -> Line {
    let mut line = drawn(f);
    if f.not_asked {
        line.detail.rows.push(vec![text(NOT_ASKED)]);
    }
    line
}

fn drawn(f: &Facts<'_>) -> Line {
    let r = Read {
        f,
        past: f.history.map(|lines| Past { lines }),
    };
    match f.now {
        Ticket::NotReady => not_assigned(&r),
        Ticket::Queued => in_line(&r),
        Ticket::Held(h) => {
            let rows = vec![vec![
                what(format!("Held by {}", h.by)),
                text(h.reason.trim()),
            ]];
            Line {
                stages: r.stages(LINE, Mark::Now, fact("held")),
                detail: Detail::on(LINE, rows),
            }
        }
        Ticket::Waits(on) => {
            let mut row = vec![
                what("Waits on other tickets"),
                Part::Issues {
                    pre: "on ".to_owned(),
                    issues: on.clone(),
                    more: 0,
                },
            ];
            if let Some((e, part)) = f.epic {
                row.push(Part::Issues {
                    pre: format!("part {part} of epic "),
                    issues: vec![e],
                    more: 0,
                });
            }
            Line {
                stages: r.stages(LINE, Mark::Now, fact("waits")),
                detail: Detail::on(LINE, vec![row]),
            }
        }
        Ticket::Blocked => Line {
            stages: r.stages(LINE, Mark::Now, fact("blocked")),
            detail: Detail::on(
                LINE,
                vec![vec![
                    what("Blocked on a ticket not named here"),
                    text(
                        "a link to another repository, or a marker or link list that does not read",
                    ),
                ]],
            ),
        },
        Ticket::Planning => planning(&r),
        Ticket::Question => question(&r),
        Ticket::Running => production(&r),
        // A plugin's phase has no stage of its own here: it is shown in
        // production, by its label's name.
        Ticket::Phase(l) => Line {
            stages: r.stages(PROD, Mark::Now, fact(l.clone())),
            detail: Detail::on(PROD, vec![vec![what(format!("In {l}"))]]),
        },
        Ticket::Refreshing => {
            let mut row = vec![what("The factory is updating the pull request")];
            if let Some(run) = f.run {
                match run.since {
                    Some(since) => row.push(Part::Since {
                        pre: "this update ".to_owned(),
                        at: since.timestamp(),
                    }),
                    // A cycle the factory gave no start is one running
                    // with no age: the line shows the age as unknown
                    // rather than lose the update or the view
                    // (tehas-industry#2838).
                    None => row.push(text("The factory did not say when this update started.")),
                }
            } else if f.runs_unread {
                row.push(text(RUNS_UNREAD));
            }
            Line {
                stages: r.stages(REVIEW, Mark::Now, fact("updating")),
                detail: Detail::on(REVIEW, vec![row]),
            }
        }
        Ticket::InReview => {
            let mut row = vec![what("Waiting for a person to merge")];
            if let Some(pr) = &f.pr {
                row.push(pr_link(pr, "", " is ready for review"));
            }
            Line {
                stages: r.stages(REVIEW, Mark::Wait, fact("waits on a person")),
                detail: Detail::asking(REVIEW, STAGES[REVIEW].0, vec![row]),
            }
        }
        Ticket::NeedsPerson => stopped(&r),
        Ticket::Done if f.shipped => shipped(&r),
        Ticket::Done => closed(&r),
    }
}

fn not_assigned(r: &Read<'_>) -> Line {
    // tehas keeps no record of who shapes an idea or since when, so the
    // stage has no fact.
    Line {
        stages: r.stages(IDEA, Mark::Now, Fact::default()),
        detail: Detail::on(IDEA, vec![vec![what("Not assigned to be worked on yet")]]),
    }
}

fn in_line(r: &Read<'_>) -> Line {
    let (row, under) = match r.f.place {
        Some(p) => {
            let mut row = vec![what(format!("{} in line", ordinal(p.at)))];
            if !p.ahead.is_empty() {
                row.push(Part::Issues {
                    pre: "ahead: ".to_owned(),
                    issues: p.ahead.iter().take(AHEAD_NAMED).copied().collect(),
                    more: p.ahead.len().saturating_sub(AHEAD_NAMED),
                });
            }
            (row, fact(ordinal(p.at)))
        }
        None => (vec![what("In line")], Fact::default()),
    };
    Line {
        stages: r.stages(LINE, Mark::Now, under),
        detail: Detail::on(LINE, vec![row]),
    }
}

/// What the box says of planning turns the status did not read whole.
const TURNS_UNREAD: &str = "The factory's planning turns could not be read.";

fn planning(r: &Read<'_>) -> Line {
    let mut row = vec![what("Drafting the plan")];
    let mut under = Fact::default();
    if r.f.turns_unread {
        row.push(text(TURNS_UNREAD));
        under = fact("not read");
    } else if let Some(t) = r.f.turn {
        // tehas gives a turn no limit: "turn 2", never "2 of N".
        row.push(value("turn ", t.turn.to_string(), ""));
        under = fact(format!("turn {}", t.turn));
        if let Some(since) = t.since {
            row.push(Part::Since {
                pre: "this turn ".to_owned(),
                at: since.timestamp(),
            });
        }
    }
    Line {
        stages: r.stages(PLAN, Mark::Now, under),
        detail: Detail::on(PLAN, vec![row]),
    }
}

fn question(r: &Read<'_>) -> Line {
    if r.in_planning() {
        let row = vec![
            what("Waiting on an answer."),
            text("The plan has one open question. Answer it."),
        ];
        return Line {
            stages: r.stages(PLAN, Mark::Now, r.last_turn()),
            detail: Detail::asking(PLAN, STAGES[PLAN].0, vec![row]),
        };
    }
    let row = vec![
        what("Waiting on an answer."),
        text("The factory asks a question. Answer it."),
    ];
    Line {
        stages: r.stages(PROD, Mark::Wait, fact("waits on a person")),
        detail: Detail::asking(PROD, STAGES[REVIEW].0, vec![row]),
    }
}

/// What the box says of a run that is in no list, where the list is not whole.
const RUNS_UNREAD: &str = "The factory could not read all of its running cycles.";

fn production(r: &Read<'_>) -> Line {
    let Some(run) = r.f.run else {
        let mut row = vec![what(AT_WORK)];
        let mut under = Fact::default();
        if r.f.runs_unread {
            row.push(text(RUNS_UNREAD));
            under = fact("not read");
        }
        return Line {
            stages: r.stages(PROD, Mark::Now, under),
            detail: Detail::on(PROD, vec![row]),
        };
    };
    let title = run
        .step
        .as_deref()
        .and_then(doing)
        .map_or_else(|| AT_WORK.to_owned(), capital);
    let mut row = vec![what(title)];
    if let Some(at) = run.round {
        row.push(Part::Round {
            at,
            limit: run.round_limit,
            stopped: false,
        });
    }
    if let Some(since) = run.step_since {
        row.push(Part::Since {
            pre: "this step ".to_owned(),
            at: since.timestamp(),
        });
    }
    let under = match (run.step_number, run.step_total) {
        (Some(n), Some(t)) => fact(format!("step {n} of {t}")),
        (Some(n), None) => fact(format!("step {n}")),
        _ => Fact::default(),
    };
    let ticks = match (run.step_number, run.step_total) {
        (Some(at), Some(total)) if at <= total => Some(Ticks { at, total }),
        _ => None,
    };
    Line {
        stages: r.stages(PROD, Mark::Now, under),
        detail: Detail {
            ticks,
            ..Detail::on(PROD, vec![row])
        },
    }
}

fn stopped(r: &Read<'_>) -> Line {
    let last = r.past.as_ref().and_then(Past::last);
    let in_plan = last.is_some_and(|c| c.kind == CycleKind::Plan);
    let at = if in_plan { PLAN } else { PROD };
    let title = match last {
        Some(_) if in_plan => "Stopped while planning".to_owned(),
        Some(c) => match c.step.as_deref().and_then(doing) {
            Some(words) => format!("Stopped while {words}"),
            None => "Stopped".to_owned(),
        },
        None => "Stopped".to_owned(),
    };
    let mut first = vec![what(title)];
    if let Some(round) = last.filter(|_| !in_plan).and_then(|c| c.round) {
        // History gives the round it stopped in, not the step's limit.
        first.push(Part::Round {
            at: round,
            limit: None,
            stopped: true,
        });
    }
    let under = match last {
        Some(c) => {
            let text = if in_plan {
                c.turn.map(|t| format!("turn {t}")).unwrap_or_default()
            } else {
                match (c.step_number, c.step_total) {
                    (Some(n), Some(t)) => format!("at step {n} of {t}"),
                    (Some(n), None) => format!("at step {n}"),
                    _ => String::new(),
                }
            };
            Fact {
                text,
                ago: seconds(c.ended),
                at: None,
            }
        }
        None => Fact::default(),
    };
    let rows = vec![
        first,
        vec![value("", "Waits on a person:", " retry or change it")],
    ];
    Line {
        stages: r.stages(at, Mark::Stop, under),
        detail: Detail {
            tone: "stop",
            ..Detail::on(at, rows)
        },
    }
}

fn shipped(r: &Read<'_>) -> Line {
    let f = r.f;
    let mut first = vec![what("Shipped")];
    if let Some(pr) = &f.pr {
        let by = pr
            .merged()
            .and_then(|(by, _)| by)
            .map(|b| format!(" by {b}"))
            .unwrap_or_default();
        first.push(pr_link(pr, "merged ", &by));
    }
    if let Some(m) = f.milestone {
        first.push(value("in ", m, ""));
    }
    let mut second = Vec::new();
    if let Some(p) = &r.past {
        if let Some(s) = p.took(CycleKind::Plan) {
            second.push(Part::Took {
                pre: "blueprint ".to_owned(),
                seconds: s,
            });
        }
        if let Some(s) = p.took(CycleKind::Work) {
            second.push(Part::Took {
                pre: "production ".to_owned(),
                seconds: s,
            });
        }
    }
    if let Some(count) = f.tokens.filter(|n| *n > 0) {
        second.push(Part::Tokens { count });
    }
    let mut rows = vec![first];
    if !second.is_empty() {
        rows.push(second);
    }
    let when =
        f.pr.and_then(|p| p.merged().map(|(_, at)| at))
            .or(f.closed_at);
    let under = Fact {
        at: when,
        ..Fact::default()
    };
    Line {
        stages: r.stages(SHIP, Mark::Done, under),
        detail: Detail::on(SHIP, rows),
    }
}

fn closed(r: &Read<'_>) -> Line {
    let reached = match &r.past {
        Some(p) if p.of(CycleKind::Work).next().is_some() => PROD,
        Some(p) if p.of(CycleKind::Plan).next().is_some() => PLAN,
        _ => LINE,
    };
    let mut row = vec![what("Closed without shipping")];
    if let Some(by) = r.f.closed_by {
        row.push(value("closed by ", by, ""));
    }
    Line {
        stages: r.stages(reached, Mark::End, Fact::default()),
        detail: Detail {
            tone: "idle",
            ..Detail::on(reached, vec![row])
        },
    }
}

/// Where `n` stands in line: the order the queue rule would start the
/// tickets that can start, as many lanes as there are, and the tickets
/// before it. None when it is not among them.
pub fn place_of(order: &queue::Order, view: &queue::View, n: u64) -> Option<Place> {
    let line = queue::pick(&queue::reconcile(order, view), view, u32::MAX, 0);
    let at = line.iter().position(|i| *i == n)?;
    Some(Place {
        at: at + 1,
        ahead: line[..at].to_vec(),
    })
}

/// A pull request from the address of its page, as `tehas history` names it:
/// the plain page, with no anchor, and a number of at most nine digits. None
/// for any other address.
pub fn change_of_link(url: &str) -> Option<Change<'_>> {
    let (_, Item::Change(no)) = item_of_page(url)? else {
        return None;
    };
    let number = no.get();
    (number <= 999_999_999 && !url.contains('#')).then_some(Change::Named { number, url })
}
