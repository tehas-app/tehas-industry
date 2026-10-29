//! Where industry keeps its programs, settings, state and secrets on a host
//! `init` set up. Rooted, so the tests can put the host in a directory.

use std::path::{Path, PathBuf};

/// The account the units run as. `init` makes it.
pub const USER: &str = "industry";
/// Its login shell. sshd runs the chat gate's forced command through it, so
/// it cannot be nologin. The account has no password, and its one key in
/// `authorized_keys` is `restrict` with that command forced.
pub const SHELL: &str = "/bin/sh";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    /// The host itself.
    pub fn system() -> Layout {
        Layout {
            root: PathBuf::from("/"),
        }
    }

    /// A host under `root`, for the tests.
    pub fn under(root: &Path) -> Layout {
        Layout {
            root: root.to_owned(),
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// The programs.
    pub fn bin(&self) -> PathBuf {
        self.at("usr/local/bin")
    }

    /// The millwright skills the chat's container gets, one directory each.
    pub fn skills(&self) -> PathBuf {
        self.at("usr/local/share/industry/skills")
    }

    /// The industry user's home, which holds the deploy key.
    pub fn home(&self) -> PathBuf {
        self.at("var/lib/industry")
    }

    /// The checkout of the settings repository.
    pub fn settings(&self) -> PathBuf {
        self.at("var/lib/industry/settings")
    }

    /// The state of one part: `loop`, `millwright` or `gateway`.
    pub fn state(&self, part: &str) -> PathBuf {
        self.at("var/lib/industry/state").join(part)
    }

    /// The encrypted credentials, where systemd looks for them by name.
    pub fn credstore(&self) -> PathBuf {
        self.at("etc/credstore.encrypted")
    }

    /// The system units.
    pub fn units(&self) -> PathBuf {
        self.at("etc/systemd/system")
    }

    /// The host's SSH key, which the chat's container pins for the gate.
    pub fn host_key(&self) -> PathBuf {
        self.at("etc/ssh/ssh_host_ed25519_key.pub")
    }

    /// The answers `init` was given. No secret is in it.
    pub fn answers(&self) -> PathBuf {
        self.at("etc/industry/init.toml")
    }
}
