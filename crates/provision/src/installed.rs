//! The record of a factory's install: which release's was begun on its
//! machine, and whether it ended. `tehas update` moves a factory to the new
//! tag before the install, so the tag the factory reports does not say that
//! the install was done, and nothing the install writes on the machine names
//! the release it was for. The drain's mark ([`Note::Drain`]) says whose the
//! drain is, never this: an upgrade of a factory that a person drained sets
//! none (tehas-app/tehas-industry#3221). The record is a note on the machine
//! ([`Note::Install`]), industry's own and never a factory file (AGENTS.md
//! rule 1). The loop does not read it: a factory under it gets its limits.

use crate::create::Runner;
use crate::hold::machine;
use crate::machines::{Fault, Machines, Note};

/// The install of a release, by its tag, as the record tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// Begun, and not known to have ended.
    Begun(String),
    /// Done to its end.
    Done(String),
}

impl Install {
    fn text(&self) -> String {
        match self {
            Install::Begun(tag) => format!("begun {tag}"),
            Install::Done(tag) => format!("done {tag}"),
        }
    }

    fn parse(text: &str) -> Option<Install> {
        match text.split_once(' ')? {
            (_, "") => None,
            ("begun", tag) => Some(Install::Begun(tag.to_owned())),
            ("done", tag) => Some(Install::Done(tag.to_owned())),
            _ => None,
        }
    }
}

/// The record on `name`'s machine. None when it carries none, as one whose
/// last install an industry before v2.2.2 made, or when it is not there. A
/// record that does not read is an error, never no record.
pub fn read<R: Runner>(runner: &R, name: &str) -> Result<Option<Install>, String> {
    tell(runner, name).map_err(|e| match e {
        Untold::Fault(why) => why,
        Untold::Unread(why) => format!(
            "{why}; a create of the drained factory writes it anew (sudo industry factory create \
             {name}; one that refuses the tag names the way)"
        ),
    })
}

/// Why the record does not tell of the install, naming no command.
pub(crate) enum Untold {
    /// The machine did not give it.
    Fault(String),
    /// Its text is no record.
    Unread(String),
}

/// [`read`], for a caller that says by itself what to do about a record that
/// tells nothing.
pub(crate) fn tell<R: Runner>(runner: &R, name: &str) -> Result<Option<Install>, Untold> {
    let on = machine(name).map_err(Untold::Fault)?;
    let text = match runner.machines().note(&on, Note::Install) {
        Ok(Some(text)) => text,
        Ok(None) | Err(Fault::NotFound(_)) => return Ok(None),
        Err(e) => return Err(Untold::Fault(e.to_string())),
    };
    let unread = || format!("the record of the install on {name} does not read: {text:?}");
    Install::parse(&text)
        .map(Some)
        .ok_or_else(|| Untold::Unread(unread()))
}

/// Keep `install` as `name`'s record.
pub fn write<R: Runner>(runner: &R, name: &str, install: &Install) -> Result<(), String> {
    runner
        .machines()
        .set_note(&machine(name)?, Note::Install, &install.text())
        .map_err(|e| e.to_string())
}

/// Keep that the install of `tag` on `name` is done. One that cannot be kept
/// is said and undoes nothing: the next upgrade at the tag only does the
/// install again.
pub(crate) fn done<R: Runner>(runner: &R, name: &str, tag: &str, say: &mut impl FnMut(&str)) {
    if let Err(e) = write(runner, name, &Install::Done(tag.to_owned())) {
        say(&format!(
            "the install is done, but its record was not kept ({e}): the next upgrade to {tag} does it again"
        ));
    }
}
