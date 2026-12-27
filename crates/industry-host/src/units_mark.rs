//! The mark of changed units ([`Layout::units_stale`]): it says which run made
//! it, and whether systemd has read the units since. A run takes away its own
//! and no other's: two may be at work at once, a pull beside an init.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use provision::layout::Layout;
use service_containers::names::put;

/// What a mark ends with once systemd has read the units, and only the
/// restarts are left to do.
const READ: &str = "read\n";

pub(crate) struct Mark {
    at: PathBuf,
    own: String,
}

fn unread(said: &str) -> &str {
    said.strip_suffix(READ).unwrap_or(said)
}

impl Mark {
    pub(crate) fn new(l: &Layout) -> Mark {
        let id = settings::secrets::random_id();
        Mark {
            at: l.units_stale(),
            own: format!(
                "{}\n",
                id.unwrap_or_else(|_| std::process::id().to_string())
            ),
        }
    }

    /// What the mark says now, if one stands.
    pub(crate) fn now(&self) -> Option<String> {
        std::fs::read_to_string(&self.at).ok()
    }

    /// Whether `said` is of units that systemd may not have read.
    pub(crate) fn is_unread(said: &str) -> bool {
        unread(said) == said
    }

    /// Before a unit changes, by a run that restarts the services itself: in
    /// the place of any other.
    pub(crate) fn make(&self) -> Result<(), String> {
        put(&self.at, &self.own).map(drop)
    }

    /// Before a unit changes, by a run that restarts nothing: one that stands
    /// stays its maker's, and is of unread units again.
    pub(crate) fn make_beside(&self) -> Result<(), String> {
        match self.now() {
            Some(said) if Mark::is_unread(&said) => Ok(()),
            Some(said) => self.edit(OpenOptions::new().write(true), |file| {
                file.set_len(unread(&said).len() as u64)
            }),
            None => self.make(),
        }
    }

    /// Once systemd has read the units, by a run that restarts nothing. `stood`
    /// is the mark as the run began. Its own goes, that one stays for the
    /// restarts, and one made since is left to who made it.
    pub(crate) fn units_read(&self, stood: Option<&str>) -> Result<(), String> {
        match self.now() {
            Some(said) if said == self.own => self.remove(),
            Some(said) if Some(said.as_str()) == stood.map(unread) => self
                .edit(OpenOptions::new().append(true), |file| {
                    file.write_all(READ.as_bytes())
                }),
            _ => Ok(()),
        }
    }

    /// Once an upgrade has restarted the services: its own mark goes, and the
    /// one that stood as it began where systemd has read the units since.
    pub(crate) fn restarted(&self, stood: Option<&str>) -> Result<(), String> {
        let before = unread(stood.unwrap_or(&self.own));
        match self.now() {
            Some(said) if said == self.own || said == format!("{before}{READ}") => self.remove(),
            _ => Ok(()),
        }
    }

    /// Changes the mark that stands. One that an init took aside meanwhile is
    /// not made again.
    fn edit(
        &self,
        how: &OpenOptions,
        does: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
    ) -> Result<(), String> {
        self.told(how.open(&self.at).and_then(|mut file| does(&mut file)))
    }

    fn remove(&self) -> Result<(), String> {
        self.told(std::fs::remove_file(&self.at))
    }

    fn told(&self, done: std::io::Result<()>) -> Result<(), String> {
        match done {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            done => done.map_err(|e| format!("{}: {e}", self.at.display())),
        }
    }
}
