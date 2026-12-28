//! The charter: which manager may do what, as the settings say it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use messages::{FactoryName, Login};
use queue::login::login_fold;
use serde::Deserialize;
use tehas_ports::Sha256;

use crate::sum::sha256;
use crate::{Action, Manager, Mode, NoAction, action, belongs, is_person};

/// The managers as the settings hold them, before any check.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawManagers {
    /// Who answers the program manager's questions.
    #[serde(default)]
    pub people: Vec<String>,
    pub program: Option<RawSeat>,
    /// Each factory's own table, which the caller takes from that factory's
    /// settings.
    #[serde(skip)]
    pub projects: BTreeMap<FactoryName, RawSeat>,
}

/// One manager's table, before any check.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSeat {
    pub pool: String,
    pub model: String,
    pub tokens_per_day: u64,
    /// A mode for each action, both as written.
    #[serde(default)]
    pub charter: BTreeMap<String, String>,
}

/// A manager that is set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seat {
    pub manager: Manager,
    /// The actions that have a line. One without is at the default mode.
    pub modes: BTreeMap<Action, Mode>,
    /// More than 0.
    pub tokens_per_day: u64,
    pub pool: String,
    pub model: String,
}

/// Every manager that is set, and the people who answer the program
/// manager's questions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Charter {
    pub seats: BTreeMap<Manager, Seat>,
    pub people: Vec<Login>,
}

/// What is wrong with one line of the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Where, as [`Charter::line`] names it.
    pub line: String,
    pub wrong: Wrong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    NoAction(NoAction),
    /// The action is another manager's.
    NotTheirs,
    NoMode,
    /// The action may go no further than this mode.
    AtMost(Mode),
    NoTokens,
    Empty,
    /// The settings have no such pool.
    NoPool,
    /// The pool has a budget and factories, which a manager would stop.
    FactorysPool,
    /// The program manager is set, and nobody is named to answer it.
    NoPeople,
    /// The text is no person's login. An app is no person.
    NoPerson,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.line)?;
        match self.wrong {
            Wrong::NoAction(why) => why.fmt(f),
            Wrong::NotTheirs => f.write_str("this manager does not have the action"),
            Wrong::NoMode => f.write_str("the mode is off, propose or decide"),
            Wrong::AtMost(mode) => write!(f, "the mode goes no further than {}", mode.as_str()),
            Wrong::NoTokens => f.write_str("a manager needs more than 0 tokens"),
            Wrong::Empty => f.write_str("it is empty"),
            Wrong::NoPool => f.write_str("there is no such pool"),
            Wrong::FactorysPool => {
                f.write_str("the pool has a budget that factories need; give managers their own")
            }
            Wrong::NoPeople => f.write_str("the program manager needs a person who answers it"),
            Wrong::NoPerson => f.write_str("it is no person's login"),
        }
    }
}

impl std::error::Error for Problem {}

/// The charter in `raw`, or everything that is wrong with it.
pub fn charter(raw: &RawManagers) -> Result<Charter, Vec<Problem>> {
    let mut problems = Vec::new();
    let people = people(raw, &mut problems);
    let program = raw.program.iter().map(|seat| (Manager::Program, seat));
    let projects = raw.projects.iter();
    let projects = projects.map(|(name, seat)| (Manager::Project(name.clone()), seat));
    let seats = program
        .chain(projects)
        .map(|(who, raw)| (who.clone(), seat(who, raw, &mut problems)))
        .collect();
    if problems.is_empty() {
        Ok(Charter { seats, people })
    } else {
        Err(problems)
    }
}

fn people(raw: &RawManagers, problems: &mut Vec<Problem>) -> Vec<Login> {
    let mut problem = |wrong| {
        let line = PEOPLE.to_owned();
        problems.push(Problem { line, wrong });
    };
    if raw.program.is_some() && raw.people.is_empty() {
        problem(Wrong::NoPeople);
    }
    let mut people: Vec<Login> = Vec::new();
    for person in &raw.people {
        match Login::new(person).filter(is_person) {
            Some(login) => people.push(login),
            None => problem(Wrong::NoPerson),
        }
    }
    people
}

fn seat(who: Manager, raw: &RawSeat, problems: &mut Vec<Problem>) -> Seat {
    let mut problem = |key: &str, wrong| {
        let line = line(&who, key);
        problems.push(Problem { line, wrong });
    };
    for (key, text) in [("pool", &raw.pool), ("model", &raw.model)] {
        if text.trim().is_empty() {
            problem(key, Wrong::Empty);
        }
    }
    if raw.tokens_per_day == 0 {
        problem("tokens_per_day", Wrong::NoTokens);
    }
    let mut modes = BTreeMap::new();
    for (word, mode) in &raw.charter {
        match allowed(&who, word, mode) {
            Ok((action, mode)) => {
                modes.insert(action, mode);
            }
            Err(wrong) => problem(word, wrong),
        }
    }
    Seat {
        modes,
        tokens_per_day: raw.tokens_per_day,
        pool: raw.pool.clone(),
        model: raw.model.clone(),
        manager: who,
    }
}

/// The action and the mode of one line, when `who` may have them.
fn allowed(who: &Manager, word: &str, mode: &str) -> Result<(Action, Mode), Wrong> {
    let action = action(word).map_err(Wrong::NoAction)?;
    if !belongs(action, who) {
        return Err(Wrong::NotTheirs);
    }
    let mode = Mode::of(mode).ok_or(Wrong::NoMode)?;
    if mode > action.at_most() {
        return Err(Wrong::AtMost(action.at_most()));
    }
    Ok((action, mode))
}

impl Charter {
    /// The mode the settings give `who` for `action`. Off for a manager that
    /// is not set, and for an action that is not its own.
    pub fn written(&self, who: &Manager, action: Action) -> Mode {
        match self.seats.get(who) {
            Some(seat) if belongs(action, who) => {
                seat.modes.get(&action).copied().unwrap_or_default()
            }
            _ => Mode::Off,
        }
    }

    /// The name of the line that holds this mode, for a refusal and for a
    /// record. A factory's manager stands in the factory's own settings.
    pub fn line(who: &Manager, action: Action) -> String {
        line(who, action.as_str())
    }

    /// The sum of everything the charter says, so that a record can name the
    /// charter it was made under. A line that says the default, and the order
    /// of the lines, change nothing.
    pub fn version(&self) -> Sha256 {
        // Each field with its length, so that no two charters read the same.
        // A record keeps the sum for good: a change of this text changes it.
        let mut text = "managers 1\n".to_owned();
        let mut field = |name: &str, value: &str| {
            text.push_str(&format!("{name} {} {value}\n", value.len()));
        };
        let people: BTreeSet<String> = self.people.iter().map(|p| login_fold(p.as_str())).collect();
        for person in &people {
            field("person", person);
        }
        for (who, seat) in &self.seats {
            match who {
                Manager::Project(factory) => field("project", factory.as_str()),
                Manager::Program => field("program", ""),
            }
            field("pool", &seat.pool);
            field("model", &seat.model);
            field("tokens", &seat.tokens_per_day.to_string());
            for action in Action::ALL.into_iter().filter(|a| belongs(*a, who)) {
                field(action.as_str(), self.written(who, action).as_str());
            }
        }
        sha256(&text)
    }
}

/// The line that names the people of the industry.
const PEOPLE: &str = "managers.people";

fn line(who: &Manager, key: &str) -> String {
    match who {
        Manager::Program => format!("managers.program.{key}"),
        Manager::Project(factory) => format!("factories.{}.manager.{key}", factory.as_str()),
    }
}

/// What the settings say of a pool of the gateway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pool {
    /// It has a budget, which counts every caller.
    pub budget: bool,
    /// A factory calls on it.
    pub factories: bool,
}

/// What is wrong with the pools the managers call on. At the budget of a pool
/// its factories start nothing, so a manager must not spend from one that has
/// both. This is the one place that says which pools a manager may use.
pub fn check_pools(charter: &Charter, pools: &BTreeMap<String, Pool>) -> Vec<Problem> {
    let wrong = |seat: &Seat| match pools.get(&seat.pool) {
        None => Some(Wrong::NoPool),
        Some(pool) if pool.budget && pool.factories => Some(Wrong::FactorysPool),
        Some(_) => None,
    };
    let seats = charter.seats.iter();
    let problems = seats.filter_map(|(who, seat)| {
        let line = line(who, "pool");
        Some(Problem {
            line,
            wrong: wrong(seat)?,
        })
    });
    problems.collect()
}

/// The mode `who` has for `action` now. A step back lowers what the settings
/// say, and nothing raises it.
pub fn in_force(
    charter: &Charter,
    stepped_back: &BTreeSet<(Manager, Action)>,
    who: &Manager,
    action: Action,
) -> Mode {
    let written = charter.written(who, action);
    if stepped_back.contains(&(who.clone(), action)) {
        written.min(Mode::Propose)
    } else {
        written
    }
}
