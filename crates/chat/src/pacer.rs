//! When to send what to pi: the administrator's messages, the factory's
//! events, the queue's notes, the pass, the hourly report and the slower
//! jobs.
//!
//! Pure: the clock comes in `Tick` and `Down`, in seconds. The session
//! feeds every input in and carries out the actions it gets back.

use crate::rpc::ToPi;
use std::collections::VecDeque;

/// What the pass asks pi for.
pub const PASS_PROMPT: &str = "Run one millwright pass.";

/// What the improve review asks pi for. The chat never pushes, so the
/// skill's own section for the chat says where the review's result goes.
pub const IMPROVE_PROMPT: &str = "Run the review of the millwright-improve skill \
as its section \"In the chat\" says.";

/// What the backlog's triage asks pi for. Phase 2 carries out only what the
/// owner approves.
pub const TRIAGE_PROMPT: &str = "Run phase 1 of the millwright-triage skill and end \
with its plan. Phase 2 waits for the owner.";

/// What goes before a `done` event, which pi gets as a turn of its own.
pub const DONE_PROMPT: &str = "A run ended. Act on it now as the millwright skill's \
references/monitoring.md says: a pull request closes its case, a stop is unstuck as the pass does.";

/// What asks pi for the report. `system.md` says how to write it.
pub const REPORT_PROMPT: &str = "Write the hourly report.";

/// Passes and events stay quiet unless something is urgent, so what they
/// did reaches the chat this often.
const REPORT_SECONDS: i64 = 3600;

/// What starts a turn for a steer pi queued as its run settled. pi puts
/// the queued steer after this prompt.
pub const STRANDED_PROMPT: &str =
    "The administrator's message that follows came as you finished. Answer it.";

/// More stops than this within `STOP_WINDOW` gives up (fail closed): a pi
/// that keeps stopping is broken in a way a restart will not mend.
const STOPS_ALLOWED: usize = 4;
const STOP_WINDOW: i64 = 3600;

/// How often each job falls due. The pass counts from its last start. The
/// slower jobs fall on the clock, at each multiple of their interval since
/// the epoch, so a restart of the chat does not put them off. Eras are not
/// among them: over MCP `factory eras` exits 69 until tehas's
/// `factory_sessions` carries the agent image.
pub use settings::Schedule;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// The clock, in seconds.
    Tick(i64),
    /// One event from the factory's watch.
    Event(String),
    /// A `done` event from the watch: a run or a planning turn ended.
    Done(String),
    /// What the administrator typed.
    Admin(String),
    /// A note that someone moved an issue in the queue.
    Moved(String),
    /// pi is running and reads its stdin.
    Up,
    /// pi is running again, and this is where it left off: it goes before
    /// anything that waited.
    Resumed(String),
    /// pi exited, at this time in seconds.
    Down(i64),
    /// pi settled: it will not continue on its own.
    TurnEnd,
    /// Subagent reports pi-rukas still owes.
    Jobs(u32),
    /// pi holds a steer that came as its run settled. pi queues a steer
    /// even when idle, and no step reads it until a run starts.
    Stranded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Send(ToPi),
    /// Start pi again.
    Restart,
    /// Stop the session for good and show why.
    GiveUp(String),
}

/// A job on a slower clock: its prompt, its interval in seconds, and when
/// it last started or the clock was first read.
#[derive(Debug)]
struct Slow {
    prompt: &'static str,
    every: i64,
    last: Option<i64>,
}

impl Slow {
    fn new(prompt: &'static str, hours: u32) -> Slow {
        Slow {
            prompt,
            every: i64::from(hours) * 3600,
            last: None,
        }
    }

    fn due(&self, now: i64) -> bool {
        self.last
            .is_some_and(|last| now.div_euclid(self.every) > last.div_euclid(self.every))
    }
}

#[derive(Debug)]
pub struct Pacer {
    pass_seconds: i64,
    /// Improve and triage, in the order they go when both are due.
    slow: [Slow; 2],
    /// The last job was the pass. When the pass and a slower job are both
    /// due they take turns, so a long pass cannot keep the others waiting.
    passed: bool,
    up: bool,
    /// From a prompt until pi settles with no report owed.
    running: bool,
    jobs: u32,
    /// The time of the last pass; none yet means the first idle tick runs one.
    last_pass: Option<i64>,
    /// The time of the last report, or of the first tick: the first report
    /// has an hour to tell of.
    last_report: Option<i64>,
    /// The administrator's messages kept while pi was down.
    admin: Vec<String>,
    /// `done` events, each a turn of its own.
    done: VecDeque<String>,
    /// Other events and queue notes, in the order they came.
    waiting: Vec<String>,
    stops: VecDeque<i64>,
    gave_up: bool,
}

impl Pacer {
    pub fn new(schedule: Schedule) -> Pacer {
        Pacer {
            pass_seconds: i64::from(schedule.pass_minutes) * 60,
            slow: [
                Slow::new(IMPROVE_PROMPT, schedule.improve_hours),
                Slow::new(TRIAGE_PROMPT, schedule.triage_hours),
            ],
            passed: false,
            // Not up until the session says so: nothing is written to a
            // process that is not known to be reading.
            up: false,
            running: false,
            jobs: 0,
            last_pass: None,
            last_report: None,
            admin: Vec::new(),
            done: VecDeque::new(),
            waiting: Vec::new(),
            stops: VecDeque::new(),
            gave_up: false,
        }
    }

    pub fn on(&mut self, input: Input) -> Vec<Action> {
        if self.gave_up {
            return Vec::new();
        }
        let mut actions = Vec::new();
        match input {
            Input::Tick(now) => {
                // The slower jobs and the report count from the first tick:
                // what fell due before the chat ran is not owed.
                for s in &mut self.slow {
                    s.last.get_or_insert(now);
                }
                self.last_report.get_or_insert(now);
                if self.idle()
                    && let Some(m) = self.job(now)
                {
                    actions.push(self.prompt(m.to_string()));
                }
            }
            Input::Admin(m) => {
                if !self.up {
                    self.admin.push(m);
                } else if self.running || self.jobs > 0 {
                    // pi refuses a prompt while it runs, and a report owed
                    // can start a run at any moment. A steer is queued
                    // either way and read at the next step.
                    actions.push(Action::Send(ToPi::Steer(m)));
                } else {
                    actions.push(self.prompt(m));
                }
            }
            Input::Done(m) => self.done.push_back(format!("{DONE_PROMPT}\n{m}")),
            Input::Event(m) | Input::Moved(m) => self.waiting.push(m),
            Input::Up => self.up(),
            Input::Resumed(summary) => {
                self.up();
                self.admin.insert(0, summary);
            }
            Input::Down(now) => {
                self.up = false;
                self.running = false;
                self.jobs = 0;
                while self.stops.front().is_some_and(|&t| t <= now - STOP_WINDOW) {
                    self.stops.pop_front();
                }
                if self.stops.len() >= STOPS_ALLOWED {
                    self.gave_up = true;
                    return vec![Action::GiveUp(format!(
                        "pi stopped {} times within an hour",
                        STOPS_ALLOWED + 1
                    ))];
                }
                self.stops.push_back(now);
                actions.push(Action::Restart);
            }
            Input::TurnEnd => {
                // With a report owed, the report starts a new run and that
                // run's end is the turn's end.
                if self.jobs == 0 {
                    self.running = false;
                }
            }
            Input::Jobs(n) => self.jobs = n,
            // A run going, or a report owed, reads it at its next step.
            Input::Stranded => {
                if self.idle() {
                    actions.push(self.prompt(STRANDED_PROMPT.to_string()));
                }
            }
        }
        actions.extend(self.flush());
        actions
    }

    fn up(&mut self) {
        self.up = true;
        self.running = false;
        // A new pi owes no reports; pi-rukas says "0" on attach too.
        self.jobs = 0;
    }

    /// The job due at `now`, if one is, marked as started.
    fn job(&mut self, now: i64) -> Option<&'static str> {
        // The report first: passes that run long are always due and would
        // keep it waiting.
        if self
            .last_report
            .is_some_and(|last| now - last >= REPORT_SECONDS)
        {
            self.last_report = Some(now);
            return Some(REPORT_PROMPT);
        }
        let pass = self
            .last_pass
            .is_none_or(|last| now - last >= self.pass_seconds);
        match self.slow.iter_mut().find(|s| s.due(now)) {
            Some(s) if self.passed || !pass => {
                s.last = Some(now);
                self.passed = false;
                Some(s.prompt)
            }
            _ if pass => {
                self.last_pass = Some(now);
                self.passed = true;
                Some(PASS_PROMPT)
            }
            _ => None,
        }
    }

    fn idle(&self) -> bool {
        self.up && !self.running && self.jobs == 0
    }

    fn prompt(&mut self, m: String) -> Action {
        self.running = true;
        Action::Send(ToPi::Prompt(m))
    }

    /// What waited goes once pi is idle: the person first, then each run's
    /// end on its own, then the other events together.
    fn flush(&mut self) -> Option<Action> {
        if !self.idle() {
            return None;
        }
        if !self.admin.is_empty() {
            let m = std::mem::take(&mut self.admin).join("\n\n");
            return Some(self.prompt(m));
        }
        if let Some(m) = self.done.pop_front() {
            return Some(self.prompt(m));
        }
        if !self.waiting.is_empty() {
            let m = std::mem::take(&mut self.waiting).join("\n");
            return Some(self.prompt(m));
        }
        None
    }
}
