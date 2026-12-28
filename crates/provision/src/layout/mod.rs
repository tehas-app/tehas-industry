//! Where industry keeps its programs, settings, state and secrets on a host
//! `init` set up. Rooted, so the tests can put the host in a directory.
//! With it, what else names the host's layout: the answers `init` keeps,
//! the system units, and the names of a release's files. The units inside
//! the containers are each container's, so this names no container. One module, which the
//! provision crate took whole (docs/plans/2026-11-21-coding-standard-v2.md,
//! I7). industry-fleet asks it too, for the fleet's directory and the
//! release names, and keeps no copy. The services' addresses on the bridge
//! are `settings::bridge`'s, since the workshop reads them too.

mod answers;
mod open;
mod release;
mod root_settings;
mod units;

/// The answers `init` keeps, the names of a release's files and the
/// system units: their modules are this one's own, and the items their
/// readers name are named here.
pub use answers::{Answers, load, parse, save};
pub use open::{mode_to_open, open_to};
pub use release::{
    EntryRefusal, INDUSTRY_MEMBER_MAX, INDUSTRY_RELEASE_BYTES_MAX, INDUSTRY_RELEASE_ENTRIES_MAX,
    ROOT, ReleaseEntry, TEHAS_FRONT, TEHAS_FRONT_MEMBER, TEHAS_INSTALLER, Unpacked, annex_files,
    annex_requires, annex_tarball, arch, checked_tehas_tarball, download, files, is_key,
    judge_unpacked, latest, named_sum, read_latest, release_is_new, sum_matches, tarball,
    tehas_front, tehas_member, tehas_tarball, top_folder, url, verify_industry, verify_signed,
    walk_release,
};
/// The signed fixture releases of [`release`], for the tests of this crate
/// and of the crates that take the `fakes` feature: the other crates build
/// their tehas releases with these, not with a tarball of their own.
#[cfg(feature = "fakes")]
pub use release::{
    signed_tehas_release, signed_tehas_release_of_key, signed_tehas_release_under_comment,
    signed_tehas_release_with_sum, tehas_fixture_key,
};
pub(crate) use root_settings::as_root;
pub use root_settings::{Loaded, effective_uid, load_settings, load_settings_each};
pub use units::{
    ADAPTER_DROPIN_NAME, ADAPTER_TEMPLATE, AdapterSpec, ENABLE, INSTANCE_ONLY, READ_FORWARD,
    READ_FORWARD_PORT, READ_PASS, adapter_dropin, adapter_unit, adapter_unit_name,
    read_forward_unit, units,
};

use std::path::{Path, PathBuf};

/// The account the units run as. `init` makes it.
pub const USER: &str = "industry";
/// Its login shell. It is in incus-admin, which is root on the host, so it
/// has none.
pub const SHELL: &str = "/usr/sbin/nologin";
/// The account the workshop's gate key logs in as. sshd runs a forced command
/// through the user's login shell, so this one has a shell, and nothing
/// else: no password, no group but its own, a home that is root's, one key
/// whose forced command is the gate, which sudo lets it run as `USER`.
pub const GATE_USER: &str = "industry-gate";
pub const GATE_SHELL: &str = "/bin/sh";
/// The file under the fleet state directory that holds the plan a person
/// is asked about.
pub const PLAN_FILE: &str = "plan.json";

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

    /// The millwright skills the workshop's container gets, one directory each.
    pub fn skills(&self) -> PathBuf {
        self.at("usr/local/share/industry/skills")
    }

    /// The industry user's home, which holds the deploy key.
    pub fn home(&self) -> PathBuf {
        self.at("var/lib/industry")
    }

    /// Where `industry upgrade` downloads and unpacks a release and copies
    /// the settings for its check: root's alone. Root runs the programs it
    /// unpacks, so the folder is not in [`Layout::home`], whose owner, the
    /// industry user, could rename a folder there and put another in its
    /// place.
    pub fn upgrade(&self) -> PathBuf {
        self.at("var/lib/industry-upgrade")
    }

    /// Which plugin versions a repository confirmed to this host: written by
    /// root alone, and so outside the `industry` user's home, and read by
    /// anyone, since a push runs as that user. The settings check and a push
    /// go by it when the repository gives no answer (#3232).
    pub fn plugin_records(&self) -> PathBuf {
        self.at("var/lib/industry-plugins")
    }

    /// Where `industry annex apply` keeps the releases of the annex `annex`,
    /// a folder per tag: root's alone, for the reason [`Layout::upgrade`]
    /// is. Root reads the program it unpacks there and installs it in the
    /// annex's container (#2527 A2). Obeya's folder is `industry-obeya`; an
    /// annex the settings register has `industry-annex-<name>`, which no name
    /// a person writes there can make another folder of industry's (#3223):
    /// one named `gate` would else have [`Layout::gate_home`].
    pub fn annex_releases(&self, annex: &str) -> PathBuf {
        if settings::view::annex::spec(annex).is_some() {
            self.at(&format!("var/lib/industry-{annex}"))
        } else {
            self.at(&format!("var/lib/industry-annex-{annex}"))
        }
    }

    /// The list of the factories whose read interface the workshop reaches, for
    /// the unit [`READ_FORWARD`]. It holds no secret. Its folder is for it
    /// alone, outside the home of the industry user, which that unit may not
    /// look into.
    pub fn read_factories(&self) -> PathBuf {
        self.at("var/lib/industry-read/factories")
    }

    /// The records of how each factory is read, which the workshop's container
    /// is shown. They hold no secret.
    pub fn read_records(&self) -> PathBuf {
        self.at("var/lib/industry-read/records")
    }

    /// The names of the factories that ever had a record in
    /// [`Layout::read_records`]. It stands in another folder than those, so that
    /// a factory whose record was lost is told from one that never had any.
    pub fn read_known(&self) -> PathBuf {
        self.at("etc/industry/read-known")
    }

    /// The lock under which [`Layout::read_factories`] and
    /// [`Layout::read_known`] are written.
    pub fn read_lock(&self) -> PathBuf {
        self.at("run/industry-read.lock")
    }

    /// The lock of `project`'s creates and upgrades. Its folder is root's
    /// alone, and gone at a reboot, as the work is.
    pub fn factory_lock(&self, project: &str) -> PathBuf {
        self.at(&format!("run/industry-factory/{project}.lock"))
    }

    /// The gate user's home, which holds only its `authorized_keys`.
    pub fn gate_home(&self) -> PathBuf {
        self.at("var/lib/industry-gate")
    }

    /// The sudoers drop-in that lets the gate user run the gate as industry.
    pub fn sudoers_gate(&self) -> PathBuf {
        self.at("etc/sudoers.d/industry-gate")
    }

    /// The checkout of the settings repository.
    pub fn settings(&self) -> PathBuf {
        self.at("var/lib/industry/settings")
    }

    /// The state of one part: `loop`, `millwright` or `gateway`.
    pub fn state(&self, part: &str) -> PathBuf {
        self.at("var/lib/industry/state").join(part)
    }

    /// industry-fleet's state directory on the host.
    pub fn fleet(&self) -> PathBuf {
        self.state("fleet")
    }

    /// industry-fleet's plan file, written before the ask.
    pub fn plan_file(&self) -> PathBuf {
        self.fleet().join(PLAN_FILE)
    }

    /// The encrypted credentials, where systemd looks for them by name.
    pub fn credstore(&self) -> PathBuf {
        self.at("etc/credstore.encrypted")
    }

    /// The system units.
    pub fn units(&self) -> PathBuf {
        self.at("etc/systemd/system")
    }

    /// The host's SSH key, which the workshop's container pins for the gate.
    pub fn host_key(&self) -> PathBuf {
        self.at("etc/ssh/ssh_host_ed25519_key.pub")
    }

    /// The answers `init` was given. No secret is in it.
    pub fn answers(&self) -> PathBuf {
        self.at("etc/industry/init.toml")
    }

    /// One empty file for each annex the settings registered whose container
    /// is launched on this host, by its name. It is there from before the
    /// launch until the annex is taken out and its container is stopped.
    /// Root's: outside the industry user's home, who could take one away.
    pub fn annex_containers(&self) -> PathBuf {
        self.at("var/lib/industry-annexes")
    }

    /// There while the secrets hold what the running gateway has not read,
    /// or `deploy/install` put a newer program in its place. An init that
    /// restarts the units calls it, and the loop's, `.taken-<id>` until then.
    pub fn gateway_stale(&self) -> PathBuf {
        self.at("etc/industry/gateway-stale")
    }

    /// The digest of what Caddy last started with: its file, its drop-in and
    /// the word it sends the workshop. Gone from before one of them changes
    /// until it has started with them, so without it nobody knows what runs,
    /// and Caddy is started again. It tells of industry's own starts alone: a
    /// person who starts Caddy with another file leaves it, and so does a
    /// release from before the record.
    pub fn caddy_started(&self) -> PathBuf {
        self.at("etc/industry/caddy-started")
    }

    /// There while the shared secrets changed since the running loop read
    /// them: it reads the App's key and ID there.
    pub fn loop_stale(&self) -> PathBuf {
        self.at("etc/industry/loop-stale")
    }

    /// There from before a systemd unit of industry's is changed until the
    /// services that run are started again for it, and throughout an upgrade's
    /// own restarts. An init that restarts them calls it as it does
    /// [`Layout::gateway_stale`].
    pub fn units_stale(&self) -> PathBuf {
        self.at("etc/industry/units-stale")
    }

    /// The lock of the run that writes the proxy's names. The file stays;
    /// only the lock on it counts.
    pub fn names_lock(&self) -> PathBuf {
        self.at("run/industry-names.lock")
    }
}

/// Whether only root can change `path` on the host `l`, right before root
/// acts on it: from the host's root down, the path and every folder above
/// it is root's, is not a link, and is written by nobody else, and the
/// path itself is a file. A user who could rename or write any of them
/// could put another file at that path between a check of its bytes and
/// their use. On the host, root is the owner of `/`; in the tests, the
/// owner of the folder the host is put under. The error is the first path
/// that fails and why.
pub fn roots_alone(l: &Layout, path: &Path) -> Result<(), (PathBuf, String)> {
    use std::os::unix::fs::MetadataExt;
    let below = path
        .strip_prefix(&l.root)
        .map_err(|_| (path.to_owned(), "is not on this host".to_owned()))?;
    let owner = std::fs::metadata(&l.root)
        .map_err(|e| (l.root.clone(), e.to_string()))?
        .uid();
    let mut at = l.root.clone();
    let mut parts = below.components();
    loop {
        let m = std::fs::symlink_metadata(&at).map_err(|e| (at.clone(), e.to_string()))?;
        let why = if m.file_type().is_symlink() {
            Some("is a link")
        } else if m.uid() != owner {
            Some("is not root's")
        } else if m.mode() & 0o022 != 0 {
            Some("can be written by others than root")
        } else if at == path && !m.is_file() {
            Some("is not a file")
        } else {
            None
        };
        if let Some(why) = why {
            return Err((at, why.to_owned()));
        }
        if at == path {
            return Ok(());
        }
        match parts.next() {
            Some(std::path::Component::Normal(n)) => at.push(n),
            _ => return Err((path.to_owned(), "is not a plain path".to_owned())),
        }
    }
}

/// A folder only root can change, made if it is not there, at mode 700:
/// one under [`Layout::upgrade`], under `/var/lib`, which the industry
/// user cannot write. The upgrade's work folder, the copy a root-run
/// `industry settings check` judges and the copies root loads the
/// settings from ([`load_settings`]) are kept in one.
pub fn root_only(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| format!("{}: {e}", dir.display()))
}
