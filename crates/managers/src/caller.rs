//! The name each manager calls a model under. The gateway keeps what a call
//! spent under it, so it stays the same from release to release.

use messages::FactoryName;

use crate::Manager;

/// The beginning of every manager's name. A factory's name has no `:`, so no
/// factory has one of these.
const MANAGER: &str = "manager:";

/// The name `who` calls under.
pub fn caller(who: &Manager) -> String {
    format!("{MANAGER}{}", seat(who))
}

/// The manager that calls under `name`, or None for any other text. The
/// settings say which factories there are: a name from outside may be of one
/// that is not.
pub fn of_caller(name: &str) -> Option<Manager> {
    match name.strip_prefix(MANAGER)?.split_once(':') {
        None if name == caller(&Manager::Program) => Some(Manager::Program),
        Some(("project", factory)) if !factory.is_empty() && !factory.contains(':') => {
            Some(Manager::Project(FactoryName::new(factory)))
        }
        _ => None,
    }
}

/// The word for `who` where only managers are named. A factory's manager has
/// `project:` in it, so that a factory called `program` has a word of its own.
pub(crate) fn seat(who: &Manager) -> String {
    match who {
        Manager::Program => "program".into(),
        Manager::Project(factory) => format!("project:{}", factory.as_str()),
    }
}
