//! One `industry upgrade` at a time on a host: the second is refused before it
//! changes anything. Both would clear and fill the same folder
//! ([`Layout::upgrade`]).
//!
//! An upgrade holds two locks from before its first change to its end: its own,
//! and the one of that folder. It takes no other lock before them. Where it
//! hands the rest to the program of the new release
//! ([`super::upgrade::CONTINUE`]) it lets go of the folder's and keeps its own,
//! and the new program takes the folder's. So there is no moment in which a
//! second upgrade finds both free: with the first program killed the second one
//! still has the folder. The new program takes nobody's word for a lock, and a
//! release that knows neither leaves both free for it.
//!
//! What an upgrade runs else, the release's settings check, its `init
//! --units-only` and its `workshop create`, asks for neither.

use files::{Held, Lock, Locked};
use provision::layout::Layout;

/// The host's upgrade, while this lives.
#[must_use = "another upgrade may begin when this is dropped"]
pub struct Only {
    _own: Option<Held>,
    folder: Option<Held>,
}

impl Only {
    /// For an upgrade that a person starts.
    pub fn new(l: &Layout) -> Result<Only, String> {
        Ok(Only {
            _own: Some(take(l, OWN, "industry upgrade")?),
            folder: Some(take(l, FOLDER, "industry upgrade")?),
        })
    }

    /// For the new release's program, which goes on with an upgrade.
    pub fn handed(l: &Layout) -> Result<Only, String> {
        let who = format!("industry upgrade {}", super::upgrade::CONTINUE);
        Ok(Only {
            _own: None,
            folder: Some(take(l, FOLDER, &who)?),
        })
    }

    /// Lets the new release's program have the folder.
    pub fn hands_over(&mut self) {
        self.folder = None;
    }
}

const OWN: &str = "industry-upgrade.lock";
const FOLDER: &str = "industry-upgrade-folder.lock";

fn take(l: &Layout, name: &str, who: &str) -> Result<Held, String> {
    let at = l.names_lock().with_file_name(name);
    let lock = Lock::new().mode(0o600).refuse_links();
    lock.take_as(&at, who).map_err(|e| match e {
        Locked::Held(path) => {
            let holder = files::holder(&path);
            format!(
                "another upgrade is at work on this host: {holder}. This one changed nothing: run \
                 it again when that one has ended, and leave the lock {path} where it is"
            )
        }
        Locked::Failed(why) => format!("{why}; nothing was changed"),
    })
}
