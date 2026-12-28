//! `industry workshop create` (spec `2026-10-29-millwright-chat.md`, "The
//! container"): the Incus system container `workshop`, beside the
//! factories, that runs `industry-workshop`.
//!
//! Like `factory create` it works the steps out first and runs them in
//! order, each skipped when what it makes is there. It runs in two parts,
//! because the second needs what the first made:
//!
//! 1. [`container_steps`]: the container, its user and directories, its
//!    tools, node, bun, pi and the pi-rukas clone at the versions the factory pins ([`crate::toolchain`]),
//!    then [`rukas_release_steps`] to the pi-rukas commit the factory follows,
//!    and, once the clone's engines are met, [`rukas_steps`]:
//!    pi-rukas's install and the gate's key pair, made in the container so
//!    the private key never leaves it. Before pi-rukas comes the container's
//!    checkout of the settings ([`settings_steps`]), which the workshop reads
//!    when it starts.
//! 2. [`workshop_steps`]: the sudoers drop-in that lets the gate's user run the
//!    gate as industry, the gate's public key as that user's one key, its
//!    command forced, then the files, programs, skills and units. Those are written as one: when the container says it
//!    has applied exactly them (a digest), they are left alone and the workshop
//!    is not restarted. The digest covers the settings the workshop reads from
//!    the clone when it starts too ([`settings::workshop_files`]), so a
//!    change to them restarts it, after the clone is pulled. The same part
//!    stands the adapter hosts the container runs of its own, its rows and
//!    units and certificates, in the order the machine's own host code
//!    stands them outside: see the section of that name at the bottom.
//!
//! Every secret reaches the container on a command's standard input, never
//! on its command line (AGENTS.md rule 5). Everything that can be checked is
//! checked before the first step (rule 2).
//!
//! The gateway key goes to the relay's user, not the workshop's. pi runs as
//! a user of its own, the agent's ([`AGENT_USER`]), started by its own unit
//! on the agent's socket, so it reads none of the workshop's secrets and
//! opens no socket of the workshop's projects (DS2 3.6). What pi needs that
//! holds a secret, the factory's MCP key, it is given a copy of its own.

mod alone;
mod mills;
mod program;

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use settings::envfile::value_of;
use sha2::{Digest, Sha256};

use crate::annex_key;
use crate::fence::{self, Fenced};
use crate::machine::{self, Built, dir_in, in_root, root, step, unless};
use crate::toolchain::{self, Toolchain};
pub use alone::{Alone, Keys, Renew, TURN, WAITS, alone, create_did_not_end, in_turn, lock_file};
use argv_owners::{git_argv, systemd_argv, systemd_argv_no_unit};
use port_site::entry::git_files;
pub(crate) use program::served_now;
pub use program::{
    AILS_SH, ANSWERS_SH, LAST_ENTRY_SH, LET_GO_SH, LIMIT_STANDS_SH, NobodyAnswers, PAST_PROXY_SH,
    PROGRAM, PROGRAM_USER, PastProxy, SERVED_BY, SET_LIMIT_SH, ServedBy, USERS_APART_SH,
    annexes_led_past, annexes_unheard, annexes_unreached, came_past_the_proxy, container_is_down,
    nobody_answers, out_to_the_disk, people_wait, program_down_command, program_down_sh,
    program_is_out_sh, program_out, program_units, program_waits_sh, quoted, say_holds,
    sockets_not_open, switch_down_sh, workshop_is_down,
};
use provision::create::{self, ISOLATED, Runner, Step, run_steps};
use provision::layout::{GATE_USER, Layout, SHELL, USER as HOST_USER};
use provision::{
    Ended, Got, Image, Kind, MachineSpec, MachineState, Machines as _, Run, STEP_BOUND, Service,
    Size, Target,
};
use provision::{
    RowEntry, cert_make, cert_pin, cert_probe, change_rows, is_hex64, is_row_id, pin_of, read_rows,
    workshop_rows,
};
use settings::view::{Place, Purpose, Row};
use tehas_ports::Scope;

mod copies;

pub use copies::{
    Forgotten, Held, files_of, forget_copies, given, given_by_create, restart_command, spellings,
};
use copies::{Given, RELAY_UNIT, WORKSHOP_UNIT, cut, take_earlier};
pub use mills::{Mill, PART_SH, chats_refused, chats_shut};
pub(crate) use mills::{ROOT as MILLS_ROOT, users};
pub(crate) use program::refuse_unhandled;
pub use program::{Handed, handed};

/// The container, and the user that runs the workshop in it. The user keeps
/// millwright's name: the sessions it runs are millwright's.
pub const CONTAINER: &str = settings::WORKSHOP_CONTAINER;
pub const USER: &str = "millwright";
pub const HOME: &str = "/home/millwright";
/// The workshop's state: transcripts, shift records, its database and the
/// clone.
pub const STATE: &str = "/var/lib/industry-workshop";
/// The read-only clone of the settings repository.
pub const CLONE: &str = "/var/lib/industry-workshop/settings";
/// Where the milestones pass keeps each factory's extra milestones, one
/// title a line in `<factory>.extra`: open industry milestones between next
/// and the backlog, which are no slot (the workshop's
/// `milestones::extra_path`). `industry doctor` names them.
pub const MILESTONES_EXTRA: &str = "/var/lib/industry-workshop/milestones";
/// The view copies of the annexes (#2528), one folder per annex named
/// for it: the annex's vouched set, the tag it was vouched at among it,
/// and the `plugin/` files of its checked package, which the workshop serves on the
/// annex's view site. Beside each copy, not in it, is its set,
/// `<annex>.set.json` ([`ANNEX_VIEW_SET`]): the digests every serve
/// checks the copy against. The folder is root's, mode 0755, and not
/// under [`STATE`], which is the workshop's user's: that user, who runs
/// the sessions, can neither write in it nor rename a copy or a set
/// aside. The copy and its set are root's and read only. The workshop's
/// own reader names the same folder (`workshop::web::annex_view::FOLDER`),
/// and a test holds the two names alike. Named here alone in this crate.
pub const ANNEX_VIEWS: &str = "/var/lib/industry-annex-views";

/// The name of an annex's set beside its view copy in [`ANNEX_VIEWS`],
/// after the annex's name (`workshop::web::annex_view::SET_BESIDE`, which
/// a test holds alike). Named here alone in this crate: the swap is given
/// the set's whole name, never a spelling of its own.
pub const ANNEX_VIEW_SET: &str = ".set.json";
/// The secrets, as files of mode 600 named by their variables.
pub const SECRETS: &str = "/var/lib/industry-workshop/secrets";
/// The App's sign-in: its key and client id, as files of mode 600 owned
/// by root under [`KEYS`], a folder of mode 700 owned by root. The
/// workshop asks no client secret and holds none: the exchange is the
/// gateway's (I-P15b). `industry-workshop serve` starts as root, reads
/// these two, and becomes [`USER`] before anything else runs. Every other
/// secret is the user's own file in [`SECRETS`].
pub const KEYS: &str = "/var/lib/industry-workshop-keys";
/// The two files of [`KEYS`], each with what a step calls it.
const SIGN_IN: [(&str, &str); 2] = [
    ("key", settings::GITHUB_APP_KEY),
    ("client id", settings::GITHUB_CLIENT_ID),
];

/// Each [`SIGN_IN`] name once under each spelling its owner-held pair holds,
/// the new one first: the owner's hand renames these secrets, so the steps
/// that take the files out, the check of the names and the start refusal
/// cover both.
fn sign_in_names() -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    for (what, name) in SIGN_IN {
        let mut spellings = [name, name];
        for (old, new) in settings::APP_SECRET_PAIRS {
            if old == name {
                spellings = [new, name];
            }
        }
        out.extend(spellings.map(|n| (what, n)));
    }
    out
}
/// The settings pull's own folder, with a token that only reads the settings
/// repository, in the two files that git's credential helper reads
/// ([`git_files`]). `industry-workshop-pull.service` names the folder.
/// [`settings_steps`] writes the two when it needs them, and serve keeps
/// them fresh.
pub const PULL_ADAPTER: &str = "/var/lib/industry-workshop/pull-adapter";
/// The millwright sessions' scratch, one directory per factory, each its
/// pi's `TMPDIR`. On disk: the container's `/tmp` is memory.
pub const SCRATCH: &str = "/var/lib/industry-workshop/tmp";
/// The digest of what the last run wrote, last of all: root's, in a folder
/// of root's.
pub(crate) const APPLIED: &str = "/var/lib/industry-workshop.applied";
/// Where a release before 2.2.0-beta.1 keeps its own digest, in the folder of
/// the workshop's user. Each ends its run with that write, and from 2.1.0 on
/// takes the file away before its first file. So the last run leaves
/// [`MOVED`] there, as that user, and [`APPLIED`] counts only while it stands.
const APPLIED_BEFORE: &str = "/var/lib/industry-workshop/applied";
/// The word at [`APPLIED_BEFORE`]. It is no digest, so a release that looks
/// there for its own finds none and writes everything.
const MOVED: &str = "moved";
/// The word at [`APPLIED`] after an unset that took copies out and finished.
/// It is no digest, so the next run writes everything.
const UNSET: &str = "unset";
/// Says `yes` where the file `$1` is the one line `$2` and `no` where it is
/// not, and nothing of the file itself.
const IS_LINE_SH: &str = "if [ -f \"$1\" ] && echo \"$2\" | cmp -s - \"$1\"; \
    then echo yes; else echo no; fi";
/// The skills from other repositories, root's and read only, in a folder of
/// root's. The user's own skills folder names each one's place here.
const REPO_SKILLS: &str = "/var/lib/industry-workshop-skills";
/// The gate's private key, as serve reads it.
pub const GATE_KEY: &str = "INDUSTRY_WORKSHOP_GATE_KEY";
/// The user every factory's sessions ran as before each had its own
/// ([`mills`]). It stays, reaches nothing, and has the records of before.
pub const AGENT_USER: &str = port_site::sites::AGENT_USER;
/// That user's folder, root's: the home, scratch and keys of the sessions of
/// before are in it, each that user's, and nothing of the workshop's is.
pub const AGENT_ROOT: &str = "/var/lib/industry-workshop-agent";
/// The home of the sessions of before.
pub const AGENT_HOME: &str = "/var/lib/industry-workshop-agent/home";
/// Their keys to the factories, a copy of the workshop's each.
pub const AGENT_KEYS: &str = "/var/lib/industry-workshop-agent/keys";
/// The folder of their memory.
pub const AGENT_MEMORY_DIR: &str = "/var/lib/industry-workshop-agent/memory";
/// Their memory: holds, lessons, asks and actions.
pub const AGENT_MEMORY: &str = "/var/lib/industry-workshop-agent/memory/memory.db";
/// Where 2.1's sessions, as the workshop's user, kept the memory.
pub const MEMORY_2_1: &str = "/home/millwright/.local/share/millwright/memory.db";
/// Where 2.1's sessions kept the memory and beside it the approvals'
/// records (`approvals/<industry>/<factory>`) and the pseudonyms' table
/// (`pseudonyms.tsv`), as the skill's scripts read them under the workshop's
/// home.
pub const DATA_2_1: &str = "/home/millwright/.local/share/millwright";
/// Where 2.1's sessions kept the pseudonyms' salt (`pseudonym.salt`).
pub const CONFIG_2_1: &str = "/home/millwright/.config/millwright";
/// Where the agent's sessions keep the pseudonyms' table: under pi's home,
/// where the skill's `pseudonym` reads it. The approvals' records sit
/// beside the memory, in [`AGENT_MEMORY_DIR`].
pub const AGENT_DATA: &str = "/var/lib/industry-workshop-agent/home/.local/share/millwright";
/// Where the agent's sessions keep the pseudonyms' salt, and their settings.
pub const AGENT_CONFIG: &str = "/var/lib/industry-workshop-agent/home/.config/millwright";
/// Root's mark, in root's folder, that 2.1's records were carried: the
/// agent can not take it away to have the workshop stopped and the carry
/// run again.
pub const CARRIED: &str = "/var/lib/industry-workshop-agent/carried";
/// The folder the carry hands 2.1's records over in: the workshop's user's,
/// read by the agent's group alone.
pub const HANDOVER_DIR: &str = "/var/lib/industry-workshop-agent/carry";
/// Exits 0 when 2.1's records need no carry: root's mark at `$1` stands, or
/// none of the places after it holds anything.
pub const CARRY_PROBE_SH: &str = "test -e \"$1\" && exit 0; shift; \
    for p; do if test -e \"$p\" || test -L \"$p\"; then exit 1; fi; done";
/// Run as the workshop's user: hands over in the folder `$1`, readable by
/// its group, the memory and a journal beside it, the pseudonyms' table and
/// the approvals' records from `$2`, and the pseudonyms' salt from `$3`.
/// Only a plain file with no other name is handed over, in a folder that
/// is no link, so no link or second name 2.1's sessions left there hands
/// the agent a file of the workshop's. Each that stands there and is not
/// handed over is said, a line each, before the mark is written. Each user
/// reads and writes only its own: root writes in neither's folder.
pub const CARRY_HAND_SH: &str = "set -e; umask 027; cd -- \"$1\"; \
    rm -rf -- memory.db memory.db-journal pseudonyms.tsv pseudonym.salt approvals; \
    skip() { echo \"not carried: $1: $2\" >&2; }; \
    one() { test -e \"$1\" || test -L \"$1\" || return 0; \
    if test -L \"$1\" || test ! -f \"$1\"; then skip \"$1\" \"a link or no plain file\"; return 0; fi; \
    if test \"$(stat -c %h -- \"$1\")\" != 1; then skip \"$1\" \"a file with another name\"; return 0; fi; \
    cp -- \"$1\" \"$2\"; chmod 0640 -- \"$2\"; }; \
    one \"$2/memory.db-journal\" memory.db-journal; one \"$2/memory.db\" memory.db; \
    one \"$2/pseudonyms.tsv\" pseudonyms.tsv; one \"$3/pseudonym.salt\" pseudonym.salt; \
    if test -L \"$2/approvals\"; then skip \"$2/approvals\" \"a link\"; exit 0; fi; \
    test -d \"$2/approvals\" || exit 0; \
    for d in \"$2\"/approvals/*; do \
    if test -L \"$d\"; then skip \"$d\" \"a link\"; continue; fi; test -d \"$d\" || continue; \
    i=${d##*/}; for f in \"$d\"/*; do mkdir -p -- \"approvals/$i\"; \
    one \"$f\" \"approvals/$i/${f##*/}\"; done; done";
/// Run as the agent's user: takes what was handed over in `$1` to its
/// places, never over a file that stands there. The memory and its journal
/// go to the folder `$2` (the journal first and the file itself last, and
/// neither when a memory stands), and the approvals' records beside them,
/// mode 640; the pseudonyms' table to `$3` and its salt to `$4`, mode 600.
/// Each is copied beside its place and renamed in, so it is carried only
/// once it is whole.
pub const CARRY_TAKE_SH: &str = "set -e; umask 027; \
    one() { test ! -e \"$2\" && test ! -L \"$2\" || return 0; \
    test -f \"$1\" && test ! -L \"$1\" || return 0; \
    cp -- \"$1\" \"$2.carry\"; chmod \"$3\" -- \"$2.carry\"; mv -f -- \"$2.carry\" \"$2\"; }; \
    if test ! -e \"$2/memory.db\"; then one \"$1/memory.db-journal\" \"$2/memory.db-journal\" 0640; \
    one \"$1/memory.db\" \"$2/memory.db\" 0640; fi; \
    one \"$1/pseudonyms.tsv\" \"$3/pseudonyms.tsv\" 0600; \
    one \"$1/pseudonym.salt\" \"$4/pseudonym.salt\" 0600; \
    for d in \"$1\"/approvals/*; do test -d \"$d\" && test ! -L \"$d\" || continue; \
    i=${d##*/}; for f in \"$d\"/*; do test -f \"$f\" && test ! -L \"$f\" || continue; \
    mkdir -p -- \"$2/approvals/$i\"; one \"$f\" \"$2/approvals/$i/${f##*/}\" 0640; done; done";
/// Where systemd reads the units that `create` writes.
const UNITS: &str = "/etc/systemd/system";
/// Where the relay's drop-in goes.
const RELAY_DROPIN_DIR: &str = "/etc/systemd/system/industry-workshop-relay.service.d";

/// The user of the relay, which alone holds the gateway key.
pub const RELAY_USER: &str = "workshop-relay";
/// The relay's own directory, which the workshop's user cannot enter.
pub const RELAY_HOME: &str = "/var/lib/industry-workshop-relay";
/// The gateway key, as the relay reads it.
pub const RELAY_KEY: &str = "/var/lib/industry-workshop-relay/gateway-key";

/// Where the relay listens in the container.
pub const RELAY_LISTEN: &str = "127.0.0.1:47810";
/// The comment that marks the gate's line in `authorized_keys`.
const GATE_COMMENT: &str = "industry-workshop-gate";

/// pi, as npm names it. Its version, and node's, bun's and pi-rukas's, are
/// the factory's ([`crate::toolchain`]).
pub const PI_PACKAGE: &str = "@earendil-works/pi-coding-agent";
/// git's credential helper in the container, tehas's own: it answers the
/// token for one origin and for nothing else, so the token is in no address,
/// no argument and no git config.
const GIT_HELPER: &str = "/usr/local/bin/tehas-git-credential";
const GIT_HELPER_TEXT: &str =
    include_str!("../../../vendor/tehas/host/sandbox/tehas-git-credential");
const PI_RUKAS: &str = "/home/millwright/pi-rukas";
/// Written in the pi-rukas clone once its installer has run at a commit.
const PI_RUKAS_INSTALLED: &str = "/home/millwright/pi-rukas/.industry-installed";

/// The skills installed in the container, from the list the release packs
/// too, so the two cannot differ.
pub fn skill_names() -> impl Iterator<Item = &'static str> {
    include_str!("../../industry/src/workshop-skills")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// The skills an earlier release put in the container and this one does not
/// ship: no record there names them, so they are cleared by name. 2.3
/// dropped remanufacture's (#3127). Deprecated: for removal in v3.0.
const SKILLS_GONE: [&str; 1] = ["millwright-remanufacture"];

/// The skills from other repositories on the host, beside the release's,
/// from `installed`, the repositories `industry upgrade` recorded: installed
/// in the container beside [`skill_names`], and read only to industry (spec
/// `2026-11-05-skills-repos.md`): nothing in the container writes them back.
/// The caller reads the host's record, so this crate reads none of its own.
pub fn repo_skill_names(installed: &[settings::InstalledSkillRepo]) -> Vec<String> {
    installed
        .iter()
        .flat_map(|r| r.skills.iter().cloned())
        .filter(|s| !skill_names().any(|n| n == s))
        .collect()
}

/// The skills on the host: the directory that holds them, one each, and the
/// repositories other than the release's that put some there, as the host's
/// record names them.
#[derive(Clone, Copy)]
pub struct Skills<'a> {
    pub dir: &'a Path,
    pub installed: &'a [settings::InstalledSkillRepo],
}

/// Where the container keeps pi's skills.
fn container_skills() -> String {
    format!("{HOME}/.pi/agent/skills")
}
/// The programs pushed in from the host.
pub const PROGRAMS: [&str; 3] = ["industry-workshop", "industry-mcp", "industry-millwright"];
/// The step after which a run, whole or cut, finds nothing applied.
fn forget_applied() -> Built<Step> {
    exec(
        "forget what was applied before",
        &["rm", "-f", "--", APPLIED],
    )
}
/// [`PROGRAMS`], and the Interface's where it has the people's address.
fn programs(c: &WorkshopMachine<'_>) -> impl Iterator<Item = &'static str> {
    PROGRAMS.into_iter().chain(c.program.map(|_| PROGRAM))
}
/// Whether `bun` meets what pi-rukas's `extension/package.json` asks of bun
/// in its `engines`. Only `>=x.y.z` is read; anything else is not guessed
/// at. `rukas` names the pi-rukas taken, for the message.
pub fn bun_engine_met(package_json: &str, bun: &str, rukas: &str) -> Result<(), String> {
    let v: serde_json::Value = serde_json::from_str(package_json)
        .map_err(|e| format!("pi-rukas's extension/package.json: {e}"))?;
    let Some(range) = v.pointer("/engines/bun") else {
        return Ok(());
    };
    let want = range
        .as_str()
        .and_then(|r| r.trim().strip_prefix(">="))
        .and_then(|r| toolchain::three(r.trim()))
        .ok_or_else(|| format!("pi-rukas asks for bun {range}, which industry cannot read"))?;
    let have = toolchain::three(bun).unwrap_or_default();
    if have >= want {
        Ok(())
    } else {
        Err(format!(
            "pi-rukas {rukas} asks for bun {range}, and the factory pins bun {bun}"
        ))
    }
}

/// What the workshop and the skills run besides node: git, jq and
/// sqlite3 for the skill's scripts, ssh for the gate, curl, xz and unzip
/// for node and bun. The adapter hosts' certificates are made and read
/// with openssl, which the image of the release the container launches
/// from already carries, as a server's own openssl comes with its system.
const PACKAGES: [&str; 8] = [
    "git",
    "jq",
    "sqlite3",
    "openssh-client",
    "ca-certificates",
    "curl",
    "xz-utils",
    "unzip",
];
const TOOLS: &str = "command -v git && command -v jq && command -v sqlite3 \
                     && command -v ssh && command -v curl && command -v xz && command -v unzip";

/// The workshop's container on the machine port. With port isolation the
/// workshop reaches the host and the outside, never a factory's machine
/// directly: it reads a factory only through its MCP name on the host.
const ON: Service = Service::Workshop;

/// What a run says when the host lacks a program or skill of a release. An
/// upgrade runs the program already on the host, and one from an older
/// release puts only the programs that release knew in place: the second
/// run, with the new program, brings the rest.
pub(crate) const SHIPPED: &str = "A newer release ships it: sudo industry upgrade, \
    then sudo industry upgrade --force --version <the same tag> when the host was on \
    a release without it, or install again";

/// Why `create` stopped: a setting or secret (78), or a failure (1).
#[derive(Debug)]
pub enum Stop {
    Settings(String),
    Failed(String),
}

/// A file written in the container, given on the command's standard input.
pub struct Put {
    pub path: String,
    pub owner: String,
    pub mode: &'static str,
    pub text: String,
}

/// What the container is made from, all of it read and checked before the
/// first step. It holds the secrets, so it has no `Debug`.
pub struct WorkshopMachine<'a> {
    pub image: &'a str,
    /// The versions the factory pins.
    pub tools: &'a Toolchain,
    /// node's tarball and its sha256, from [`Toolchain::node_tarball`].
    pub node: (&'a str, &'a str),
    /// bun's zip and its sha256, from [`Toolchain::bun_zip`].
    pub bun: (&'a str, &'a str),
    /// The host's programs, `industry-workshop` and `industry-mcp` among them.
    pub bin: &'a Path,
    /// The adapter hosts' programs on the host, a folder for each release.
    pub adapters: PathBuf,
    /// The skills on the host, one directory each.
    pub skills: &'a Path,
    /// The skills from other repositories among them, from
    /// [`repo_skill_names`].
    pub repo_skills: Vec<String>,
    /// The gate as industry runs it, from [`gate_command`].
    pub gate_command: String,
    /// The gate user's `authorized_keys`.
    pub gate_keys: PathBuf,
    /// The industry user's `authorized_keys`, where an earlier build put
    /// the gate's key.
    pub industry_keys: PathBuf,
    /// The sudoers drop-in for the gate user.
    pub sudoers: PathBuf,
    /// The files, in the order they are written.
    pub puts: Vec<Put>,
    /// Where the Interface's program answers people, where it has their
    /// address ([`ServedBy::Program`]).
    pub program: Option<SocketAddr>,
    /// Whether the people's address is held for a workshop that answers there
    /// itself, and is let go of right before it starts.
    pub lets_go: bool,
    /// `[workshop] url`, which is in none of those files: the workshop reads it from
    /// the clone when it starts.
    pub url: Option<&'a str>,
    /// The settings the workshop reads from the clone when it starts, from
    /// [`settings::workshop_files`] for every factory, since the workshop
    /// lists them all. The workshop reads them once, so they go into the
    /// [`digest`], and a change to any of them restarts it. Whole files, not
    /// the parts read: a part left out would be missed again, and a restart a
    /// change did not need costs a moment, the sessions resuming from the
    /// state.
    pub start_settings: Vec<(String, Vec<u8>)>,
    /// The factories of the chat, each with a user of its own.
    pub mills: &'a [Mill],
    /// The users that no factory of the chat has any more and whose sessions
    /// can still start.
    pub shut: Vec<String>,
    /// Every user that no factory of the chat has any more.
    pub gone: Vec<String>,
    /// The users behind the network fence: each factory's, those that no
    /// factory has any more, and each adapter host's.
    pub behind: Vec<String>,
    /// The bridge's address, on which the fence lets no user reach a port
    /// but the one or two it needs.
    pub bridge: IpAddr,
}

/// What the container answered once its first part was made.
pub struct Found {
    /// The gate's public key, `ssh-ed25519 <base64>`.
    pub gate_public: String,
    /// The gate user's `authorized_keys` as it is.
    pub gate_keys: String,
    /// The industry user's `authorized_keys` as it is.
    pub industry_keys: String,
    /// The sudoers drop-in as it is.
    pub sudoers: String,
    /// The digest the container says it has applied.
    pub applied: Option<String>,
    /// The digest of what this run would write.
    pub digest: String,
    /// The skills from other repositories the container has, as its own
    /// record of them says, so a skill a repository dropped does not stay.
    pub repo_skills: Vec<String>,
    /// Whether the container's checkout of the settings is at the host's
    /// commit. The digest covers the host's settings, so a run that starts
    /// the workshop on others does not record it.
    pub at_hosts: bool,
}

pub(crate) fn strings(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

/// `cmd` in the workshop's container as root, a step of [`STEP_BOUND`].
fn exec(what: &str, cmd: &[&str]) -> Built<Step> {
    in_root(what, ON, cmd)
}

/// `cmd` in the container as its user, in `cwd`, with `env`, asked as a
/// question is. runuser is no login, so the home is named here.
fn as_user(cwd: &str, env: &[(&str, &str)], cmd: &[&str]) -> Built<Run> {
    let mut all = vec![("HOME", HOME), ("USER", USER)];
    all.extend_from_slice(env);
    machine::as_user(USER, cwd, &all, cmd)
}

/// `cmd` as the container's user in `cwd`, a step of [`STEP_BOUND`].
fn user_step(what: &str, cwd: &str, env: &[(&str, &str)], cmd: &[&str]) -> Built<Step> {
    step(what, ON, as_user(cwd, env, cmd)?, STEP_BOUND)
}

/// A directory in one of the user's, made by the user.
fn dir(path: &str, mode: &str) -> Built<Step> {
    Ok(unless(
        user_step(
            &format!("make {path}"),
            HOME,
            &[],
            &["install", "-d", "-m", mode, "--", path],
        )?,
        ON,
        root(&["test", "-d", path])?,
    ))
}

/// `paths`, in folders of the user's, taken away by the user.
fn user_rm(what: &str, how: &str, paths: &[&str]) -> Built<Step> {
    user_step(what, HOME, &[], &[&["rm", how, "--"], paths].concat())
}

fn dir_of(owner: &str, path: &str, mode: &str) -> Built<Step> {
    dir_in(ON, owner, path, mode)
}

/// The Incus adapter's script that writes standard input to a file beside
/// it, then renames it over ([`provision::PUT_SH`]). The host's own files go
/// the same way.
pub const PUT_SH: &str = provision::PUT_SH;

/// `text` as a file of `owner` on the host, written by [`PUT_SH`], which has
/// it from the step's input and is told its length.
pub(crate) fn host_put(name: &str, path: &str, owner: &str, mode: &str, text: String) -> Step {
    let len = text.len().to_string();
    Step::new(
        name,
        "sh",
        strings(&["-c", PUT_SH, "put", path, owner, mode, &len]),
    )
    .input(text)
}

fn put(p: &Put) -> Built<Step> {
    machine::put_in(ON, p)
}

/// The container, running; its tools, with the check that its nftables takes
/// the fence's rules; and its user, its directories, pi and pi-rukas, and the
/// gate's key pair. The tools come before anything of the workshop's is
/// touched, so one that has no fence yet and cannot have it stays as it was.
pub fn container_steps(c: &WorkshopMachine<'_>) -> Built<[Vec<Step>; 3]> {
    let t = c.tools;
    let pi_at = format!("test \"$(pi --version)\" = {}", t.pi);
    let node_at = format!("test \"$(node --version)\" = v{}", t.node);
    let (node_url, node_sha) = c.node;
    let top = node_url
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .trim_end_matches(".tar.xz");
    // Into /usr/local, where npm then puts pi, without the tarball's own
    // notes at its top. The last test makes the step fail when node is not
    // the pinned one, whatever the image had.
    let node_install = format!(
        "d=\"$(mktemp -d)\" && curl -fsSL --proto =https -o \"$d/node.tar.xz\" {node_url} \
         && echo \"{node_sha}  $d/node.tar.xz\" | sha256sum -c --quiet \
         && tar -xJf \"$d/node.tar.xz\" -C /usr/local --strip-components=1 --no-same-owner \
         --anchored --no-wildcards --exclude={top}/CHANGELOG.md --exclude={top}/README.md \
         --exclude={top}/LICENSE && rm -rf \"$d\" && {node_at}"
    );
    let bun_at = format!("test \"$(bun --version)\" = {}", t.bun);
    let (bun_url, bun_sha) = c.bun;
    let bun_install = format!(
        "d=\"$(mktemp -d)\" && curl -fsSL --proto =https -o \"$d/bun.zip\" {bun_url} \
         && echo \"{bun_sha}  $d/bun.zip\" | sha256sum -c --quiet \
         && unzip -q -j \"$d/bun.zip\" '*/bun' -d \"$d\" \
         && install -m 0755 \"$d/bun\" /usr/local/bin/bun && rm -rf \"$d\" && {bun_at}"
    );
    // No Docker runs here, so pi-rukas has no sandbox image and nothing in
    // the container can start one: no nesting.
    let spec = MachineSpec {
        image: Image::new(c.image).map_err(|e| e.to_string())?,
        size: Size::new(2, 4 * 1024).map_err(|e| e.to_string())?,
        apparmor: None,
        nic: ISOLATED,
        kind: Kind::Service,
    };
    let made = machine::isolated_steps(ON, spec)?;
    let have = root(&["sh", "-c", TOOLS])?;
    let mut tools = vec![
        unless(machine::apt_update(ON)?, ON, have.clone()),
        unless(
            machine::apt_install("install the tools", ON, &PACKAGES)?,
            ON,
            have,
        ),
    ];
    tools.extend(fence::nftables()?);
    let mut steps = vec![
        unless(
            exec(
                "make the workshop's user",
                &["useradd", "--create-home", "--shell", "/bin/bash", USER],
            )?,
            ON,
            root(&["id", "-u", USER])?,
        ),
        dir_of(USER, STATE, "0750")?,
        dir(SECRETS, "0700")?,
        dir(&crate::read::keys_folder(), "0700")?,
        dir(PULL_ADAPTER, "0700")?,
        dir(SCRATCH, "0700")?,
        dir_of("root", KEYS, "0700")?,
        unless(
            exec(
                "make the relay's user",
                &[
                    "useradd",
                    "--system",
                    "--user-group",
                    "--no-create-home",
                    "--shell",
                    "/usr/sbin/nologin",
                    RELAY_USER,
                ],
            )?,
            ON,
            root(&["id", "-u", RELAY_USER])?,
        ),
        dir_of(RELAY_USER, RELAY_HOME, "0700")?,
    ];
    // What the sessions of before had, which the records of 2.1 are carried to.
    steps.extend(mills::user_steps(AGENT_USER, AGENT_ROOT)?);
    steps.push(
        // Where the workshop's user hands 2.1's records to the agent's.
        machine::dir_of(ON, USER, AGENT_USER, HANDOVER_DIR, "2750")?,
    );
    steps.extend(mills::ground(c.mills)?);
    if c.program.is_some() {
        steps.extend(program::user_steps()?);
    }
    steps.push(program::dropins()?);
    steps.push(dir_of("root", RELAY_DROPIN_DIR, "0755")?);
    for d in [".ssh", ".config", ".config/millwright", ".pi", ".pi/agent"] {
        steps.push(dir(&format!("{HOME}/{d}"), "0700")?);
    }
    // pi reads its skills and extensions where the workshop keeps them, by
    // the binds of the sessions' units alone: the workshop's home stays closed.
    steps.push(dir(&format!("{HOME}/.pi/agent/skills"), "0755")?);
    steps.extend([
        unless(
            exec(
                &format!("install node {}", t.node),
                &["sh", "-c", &node_install],
            )?,
            ON,
            root(&["sh", "-c", &node_at])?,
        ),
        unless(
            exec(
                &format!("install bun {}", t.bun),
                &["sh", "-c", &bun_install],
            )?,
            ON,
            root(&["sh", "-c", &bun_at])?,
        ),
        // --ignore-scripts as pi's own instructions have it: pi needs no
        // lifecycle script, and none of its dependencies runs one here.
        unless(
            exec(
                &format!("install pi {}", t.pi),
                &[
                    "npm",
                    "install",
                    "-g",
                    "--ignore-scripts",
                    &format!("{PI_PACKAGE}@{}", t.pi),
                ],
            )?,
            ON,
            root(&["sh", "-c", &pi_at])?,
        ),
        unless(
            user_step(
                "clone pi-rukas",
                HOME,
                &[],
                &git_argv(&["clone", "--quiet", &t.rukas_repo, PI_RUKAS]),
            )?,
            ON,
            root(&["test", "-d", &format!("{PI_RUKAS}/.git")])?,
        ),
    ]);
    Ok([made, tools, steps])
}

/// The `git ls-remote --tags` of pi-rukas, as the container's user, which
/// [`Toolchain::rukas_target`] reads.
pub fn rukas_tags(t: &Toolchain) -> Built<Run> {
    as_user(
        HOME,
        &[],
        &git_argv(&["ls-remote", "--tags", &t.rukas_repo]),
    )
}

/// The pi-rukas clone moved to `commit`, the one the factory follows. A
/// clone already at it is left alone; a re-pointed tag or a newer release
/// is fetched and checked out.
pub fn rukas_release_steps(commit: &str) -> Built<Vec<Step>> {
    let rukas_at = format!("test \"$(git -C {PI_RUKAS} rev-parse HEAD)\" = {commit}");
    let at = as_user(HOME, &[], &["sh", "-c", &rukas_at])?;
    Ok(vec![
        unless(
            user_step(
                "fetch pi-rukas",
                HOME,
                &[],
                &git_argv(&[
                    "-C", PI_RUKAS, "fetch", "--quiet", "--tags", "--force", "origin",
                ]),
            )?,
            ON,
            at.clone(),
        ),
        unless(
            user_step(
                "move pi-rukas to the commit the factory follows",
                HOME,
                &[],
                &git_argv(&["-C", PI_RUKAS, "checkout", "-q", "--detach", commit]),
            )?,
            ON,
            at,
        ),
    ])
}

/// The toolchain of the text of a factory's versions.env. A value industry
/// cannot read is a bad setting, which stops the verb with 78.
pub fn toolchain_of(versions: &str) -> Result<Toolchain, Stop> {
    toolchain::parse(versions)
        .map_err(|e| Stop::Settings(format!("vendor/tehas/host/versions.env: {e}")))
}

/// pi-rukas in the container, once its clone is there: moved to the commit
/// the factory follows, its engines checked against the pinned bun, then
/// installed. A line asks upstream for its tags; a pinned commit asks
/// nothing, and a commit the fetch does not bring stops at the checkout.
pub fn rukas<R: Runner>(r: &R, tools: &Toolchain, say: &mut impl FnMut(&str)) -> Result<(), Stop> {
    let refs = if tools.rukas_needs_tags() {
        let tags = rukas_tags(tools).map_err(Stop::Failed)?;
        machine::asked(r, ON, &tags).ok_or_else(|| {
            Stop::Failed(format!(
                "{}: no answer to git ls-remote --tags",
                tools.rukas_repo
            ))
        })?
    } else {
        String::new()
    };
    let (commit, what) = tools.rukas_target(&refs).ok_or_else(|| {
        Stop::Failed(format!(
            "{}: no commit for {:?}, which the factory follows",
            tools.rukas_repo, tools.rukas_follow
        ))
    })?;
    say(&format!("pi-rukas: {what} ({commit})"));
    let moved = rukas_release_steps(&commit).map_err(Stop::Failed)?;
    run_steps(r, &moved, say).map_err(Stop::Failed)?;
    let package = machine::read(r, ON, &format!("{PI_RUKAS}/extension/package.json"))
        .ok()
        .flatten()
        .ok_or_else(|| Stop::Failed("pi-rukas's extension/package.json: not there".to_owned()))?;
    bun_engine_met(&package, &tools.bun, &format!("{what} ({commit})")).map_err(Stop::Failed)?;
    run_steps(r, &rukas_steps().map_err(Stop::Failed)?, say).map_err(Stop::Failed)
}

/// git's credential helper, root's in the container.
fn git_helper() -> Put {
    Put {
        path: GIT_HELPER.to_owned(),
        owner: "root".to_owned(),
        mode: "0755",
        text: GIT_HELPER_TEXT.to_owned(),
    }
}

/// The token `token` beside git's helper in the container, and with them the
/// checkout of the settings repository `name`: cloned, or, where one stands,
/// brought forward. A clone is made beside its place and renamed into it as
/// the last step, so one that is cut never stands there. git alone reads the
/// two files, and its answer is for `origin`. The empty helper first takes
/// out what the checkout's own config names: one that 2.1 made asks gh there.
pub fn settings_steps(origin: &str, name: &str, token: &str, stands: bool) -> Built<Vec<Step>> {
    let helper = format!("credential.helper=!{GIT_HELPER} {origin}");
    let url = format!("{origin}/{name}.git");
    let new = format!("{CLONE}.new");
    let mut words = vec!["-c", "credential.helper=", "-c", &helper];
    let what = if stands {
        words.extend(["-C", CLONE, "pull", "--ff-only", "--quiet"]);
        "bring the settings checkout forward"
    } else {
        // A push URL that is no repository: the workshop only reads it.
        words.extend(["clone", "--quiet", "--config"]);
        words.extend(["remote.origin.pushurl=read-only", &url, &new]);
        "clone the settings"
    };
    let mut steps = vec![put(&git_helper())?];
    steps.extend(pull_files_steps(token)?);
    if !stands {
        steps.push(user_step(
            &format!("clear {new}, where a clone that was cut is left"),
            HOME,
            &[],
            &["rm", "-rf", "--", &new],
        )?);
    }
    steps.push(user_step(
        what,
        HOME,
        &[
            ("TEHAS_CREDENTIAL_DIR", PULL_ADAPTER),
            ("GIT_TERMINAL_PROMPT", "0"),
        ],
        &git_argv(&words),
    )?);
    if !stands {
        steps.push(user_step(
            "put the clone of the settings in its place",
            HOME,
            &[],
            &["mv", "-T", "--", &new, CLONE],
        )?);
    }
    Ok(steps)
}

/// The token `token` in the two files of [`PULL_ADAPTER`] that git's
/// helper reads, the workshop's user's alone.
fn pull_files_steps(token: &str) -> Built<Vec<Step>> {
    git_files(token)?
        .into_iter()
        .map(|(name, text)| {
            put(&Put {
                path: format!("{PULL_ADAPTER}/{name}"),
                owner: USER.to_owned(),
                mode: "0600",
                text,
            })
        })
        .collect()
}

/// Whether both files of [`PULL_ADAPTER`] that git's helper reads are there
/// and not empty.
fn pull_files_there<R: Runner>(r: &R) -> Built<bool> {
    for name in port_site::entry::GIT_FILES {
        let at = format!("{PULL_ADAPTER}/{name}");
        if !machine::holds(r, ON, &root(&["test", "-s", &at])?) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A token that reads the files of the settings repository `name` and
/// nothing else, minted on the machine's own row of it. An answer for another
/// project or another scope is not used.
///
/// A public repository waits for it as well, though git would ask for no
/// token there. Nothing on the host says that a repository is public, a
/// public one can be made private, and the App is installed on the settings
/// repository either way, since the workshop acts there. So there is one road,
/// as in 2.1.
fn settings_token<R: Runner>(r: &R, name: &str) -> Result<String, String> {
    let minted = provision::releases::mint_of(r, name, Scope::Files)?;
    if minted.scope != Scope::Files || !minted.project.as_str().eq_ignore_ascii_case(name) {
        return Err(format!(
            "the token asked to read the files of {name} came for {} with the scope {:?}, and is not used",
            minted.project.as_str(),
            minted.scope
        ));
    }
    Ok(minted.token.secret.expose().to_owned())
}

/// What a run did to the container's checkout of the settings.
struct Checkout {
    /// This run cloned it or pulled it.
    moved: bool,
    /// It ended at the commit of the host's checkout.
    at_hosts: bool,
}

/// The container's checkout of the settings, without which the workshop does
/// not start. Where none stands it is cloned, and a failure stops the run.
/// One that stands is kept, whichever release made it: it is brought forward
/// when the host's checkout is at another commit, and a failure there is
/// said, since the workshop runs on what it has. A folder there that git
/// names no commit of, or with nothing at `industry`, the industry file's
/// path in it, is what a clone that was cut leaves: it stops the run, and a
/// person decides what becomes of it.
fn settings_checkout<R: Runner>(
    r: &R,
    repo: &Path,
    origin: &str,
    name: &str,
    industry: &str,
    say: &mut impl FnMut(&str),
) -> Result<Checkout, Stop> {
    let holds = |cmd: &[&str]| root(cmd).map(|run| machine::holds(r, ON, &run));
    let head = git_argv(&["-C", CLONE, "rev-parse", "HEAD"]);
    let head = as_user(HOME, &[], &head).map_err(Stop::Failed)?;
    let hosts = asked_of_checkout(r, repo, &["rev-parse", "HEAD"]);
    let stands = holds(&["test", "-e", CLONE]).map_err(Stop::Failed)?;
    if stands {
        let has = machine::asked(r, ON, &head);
        let lacks = if has.is_none() {
            Some("git names no commit in it".to_owned())
        } else if !holds(&["test", "-s", industry]).map_err(Stop::Failed)? {
            Some(format!("{industry} is missing or empty"))
        } else {
            None
        };
        if let Some(why) = lacks {
            return Err(Stop::Failed(format!(
                "{CLONE} in the workshop's container is no whole checkout of the settings: {why}, \
                 as a clone that was cut leaves it. It is left as it is: move it aside, then run \
                 sudo industry workshop create again"
            )));
        }
        if has == hosts {
            say("the settings checkout: already there");
            pull_files(r, name, say).map_err(Stop::Failed)?;
            return Ok(Checkout {
                moved: false,
                at_hosts: true,
            });
        }
    }
    let done = settings_token(r, name)
        .and_then(|token| run_steps(r, &settings_steps(origin, name, &token, stands)?, say));
    match done {
        Err(e) if stands => {
            say(&format!(
                "the settings checkout in the container stays at the commit it has: {e}; \
                 {MINT_PACE}, and sudo industry workshop create tries it again"
            ));
            Ok(Checkout {
                moved: false,
                at_hosts: false,
            })
        }
        Err(e) => Err(Stop::Failed(format!(
            "the workshop's container has no checkout of the settings, and the workshop does not \
             start without one: {e}. When that is mended, {MINT_PACE}, and run sudo industry \
             workshop create again"
        ))),
        Ok(()) => {
            let has = machine::asked(r, ON, &head);
            let at_hosts = has.is_some() && has == hosts;
            if !at_hosts {
                say(&format!(
                    "the settings checkout in the container is at another commit than the host's, \
                     {}: the host's waits for its next pull, or one of the two has commits of its \
                     own or another origin. Once they agree, run sudo industry workshop create \
                     again",
                    repo.display()
                ));
            }
            Ok(Checkout {
                moved: true,
                at_hosts,
            })
        }
    }
}

/// The settings pull's own files for a checkout that needs no pull of this
/// run, when they are not there: a checkout that 2.1 made has none, since
/// its pull kept its login elsewhere, and the workshop writes them only once
/// it serves. The run starts the pull before that, so without them its first
/// pull failed with no credential (tehas-app/tehas-industry#3171). A token
/// that cannot be minted is said, and the run goes on: the workshop writes
/// the files once it serves, and the timer pulls again.
fn pull_files<R: Runner>(r: &R, name: &str, say: &mut impl FnMut(&str)) -> Built<()> {
    if pull_files_there(r)? {
        return Ok(());
    }
    let written =
        settings_token(r, name).and_then(|token| run_steps(r, &pull_files_steps(&token)?, say));
    if let Err(e) = written {
        say(&format!(
            "the settings pull has no token in {PULL_ADAPTER} until the workshop writes one: {e}; \
             {MINT_PACE}, and sudo industry workshop create tries it again"
        ));
    }
    Ok(())
}

/// What a person who runs the command again needs to know of the token it
/// asks: an ask within the minute is refused, whatever the first one met.
const MINT_PACE: &str = "wait a minute, since the gateway gives one such token a minute";

/// pi-rukas's own install, once [`bun_engine_met`] has read the clone, and
/// the gate's key pair.
pub fn rukas_steps() -> Built<Vec<Step>> {
    let rukas_installed =
        format!("test \"$(cat {PI_RUKAS_INSTALLED})\" = \"$(git -C {PI_RUKAS} rev-parse HEAD)\"");
    let gate_key = format!("{SECRETS}/{GATE_KEY}");
    Ok(vec![
        // Its installer skips the sandbox image where there is no Docker,
        // as here. The mark says which commit was installed, so a moved
        // clone is installed again.
        unless(
            user_step(
                "install pi-rukas",
                PI_RUKAS,
                &[],
                &[
                    "sh",
                    "-c",
                    &format!("./install.sh && git rev-parse HEAD > {PI_RUKAS_INSTALLED}"),
                ],
            )?,
            ON,
            as_user(HOME, &[], &["sh", "-c", &rukas_installed])?,
        ),
        unless(
            user_step(
                "make the gate's key pair",
                HOME,
                &[],
                &[
                    "ssh-keygen",
                    "-q",
                    "-t",
                    "ed25519",
                    "-N",
                    "",
                    "-C",
                    GATE_COMMENT,
                    "-f",
                    &gate_key,
                ],
            )?,
            ON,
            root(&["test", "-s", &gate_key])?,
        ),
    ])
}

/// The gate's key pair and its line on the host taken away, for a run that
/// makes and writes both anew. The pair goes first: from then on every run,
/// without the word too, makes another pair and writes its line over the old
/// one. The line alone gone would be written again from the pair that stands.
fn no_gate_key(line: &Path) -> Built<Vec<Step>> {
    let key = format!("{SECRETS}/{GATE_KEY}");
    Ok(vec![
        in_root(
            "take the gate's old key pair away",
            ON,
            &["rm", "-f", "--", &key, &format!("{key}.pub")],
        )?,
        Step::new(
            "end the gate's old key on the host",
            "rm",
            strings(&["-f", "--", &line.display().to_string()]),
        ),
    ])
}

/// The gate user's `authorized_keys`: the gate's key, and only it. sshd
/// runs the command through the user's shell, and sudo runs it as industry.
pub fn gate_keys(command: &str, public: &str) -> String {
    format!("restrict,command=\"sudo -n -u {HOST_USER} {command}\" {public} {GATE_COMMENT}\n")
}

/// The sudoers drop-in: the gate user may run exactly the gate as industry,
/// and keeps no variable but the request.
pub fn sudoers(command: &str) -> String {
    format!(
        "# Written by industry workshop create: the workshop's gate key logs in as\n\
         # {GATE_USER}, which may run the gate as {HOST_USER} and nothing else.\n\
         Defaults:{GATE_USER} env_keep = \"SSH_ORIGINAL_COMMAND\"\n\
         {GATE_USER} ALL = ({HOST_USER}) NOPASSWD: {command}\n"
    )
}

/// Whether the workshop's container, [`CONTAINER`], is here yet. The port's
/// strict read answers: a read that cannot answer is an error, never a
/// container that is not there.
pub fn has_container<R: Runner>(r: &R) -> Got<bool> {
    r.machines().exists(&Target::Service(ON))
}

fn is_gate_line(l: &str) -> bool {
    let l = l.trim_end();
    l.ends_with(&format!(" {GATE_COMMENT}"))
}

/// The gate on the host, then, unless the container has applied them
/// already, the files, programs, skills and units, and a restart. `hosts`
/// takes the container's adapter hosts down and up, after the one reload.
pub fn workshop_steps(c: &WorkshopMachine<'_>, f: &Found, hosts: Vec<Step>) -> Built<Vec<Step>> {
    let mut steps = Vec::new();
    let rules = sudoers(&c.gate_command);
    if f.sudoers != rules {
        // Checked beside the drop-in and renamed over it, so sudo never
        // reads a file visudo refused. sudo skips a name with a dot.
        let at = c.sudoers.display().to_string();
        let new = c
            .sudoers
            .with_file_name(".industry-gate.new")
            .display()
            .to_string();
        steps.extend([
            host_put(
                "the gate's sudoers rule, beside the one in use",
                &new,
                "root:root",
                "0440",
                rules,
            ),
            Step::new(
                "check the gate's sudoers rule",
                "visudo",
                strings(&["-cf", &new]),
            ),
            Step::new(
                "put the gate's sudoers rule in place",
                "mv",
                strings(&["-f", &new, &at]),
            ),
        ]);
    }
    let ssh = c
        .gate_keys
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let keys = c.gate_keys.display().to_string();
    // root's, so the gate's user cannot change what its key may run.
    steps.push(
        Step::new(
            "make the gate user's .ssh",
            "install",
            strings(&["-d", "-m", "0755", "-o", "root", "-g", "root", &ssh]),
        )
        .unless_cmd("test", &["-d", &ssh]),
    );
    let want = gate_keys(&c.gate_command, &f.gate_public);
    if f.gate_keys != want {
        steps.push(host_put(
            "let the gate's key run the gate, and nothing else",
            &keys,
            "root:root",
            "0644",
            want,
        ));
    }
    if f.industry_keys.lines().any(is_gate_line) {
        // sed keeps the file's owner and mode, and every other key.
        steps.push(Step::new(
            "take the gate's key off the industry user",
            "sed",
            strings(&[
                "-i",
                "-e",
                &format!("/ {GATE_COMMENT}[[:space:]]*$/d"),
                &c.industry_keys.display().to_string(),
            ]),
        ));
    }
    if f.applied.as_deref() == Some(f.digest.as_str()) {
        steps.extend(hosts);
        return Ok(steps);
    }
    let (units, files): (Vec<&Put>, Vec<&Put>) = c
        .puts
        .iter()
        .partition(|p| p.path.starts_with("/etc/systemd/"));
    // Both cleared before the first file and written after the last step, the
    // adapter hosts' starts among them, so a run that stops between them is
    // taken as nothing applied by the next one, of this release or of an
    // earlier. An earlier one, from 2.1.0 on, takes what stands at the second
    // place away before its first file: the run of this release after it,
    // whole or cut, finds nothing applied either.
    steps.push(forget_applied()?);
    steps.push(user_rm(
        "forget what an earlier release applied",
        "-f",
        &[APPLIED_BEFORE],
    )?);
    for p in files {
        steps.push(put(p)?);
    }
    // A run before the relay left the key where pi can read it.
    steps.push(user_rm(
        "take the gateway key out of workshop's secrets",
        "-f",
        &[&format!(
            "{SECRETS}/{}",
            settings::gateway_key_env(settings::MILLWRIGHT)
        )],
    )?);
    // The sign-in stands in root's KEYS folder: a run that writes takes the
    // files out of the secrets, with the name a put writes first: the App's
    // key under either spelling of its pair.
    for (what, name) in sign_in_names() {
        steps.push(user_rm(
            &format!("take the {what} of the adapter's app out of workshop's secrets"),
            "-f",
            &[
                &format!("{SECRETS}/{name}"),
                &cut(&format!("{SECRETS}/{name}")),
            ],
        )?);
    }
    steps.push(patrol_left_on_host(c.bin));
    for p in programs(c) {
        steps.push(machine::install(ON, c.bin, p, p)?);
    }
    // The adapter hosts' own program, from the host's pinned folder, which
    // the digest above covers file by file: cleared first, so a release with
    // other files in it leaves none of the old ones, and kept root's and
    // read only, since every row's unit runs it. The rows themselves say
    // whether the container runs any: their units are among the puts.
    let adapter_run = c.puts.iter().any(|p| adapter_row_id(&p.path).is_some());
    if adapter_run {
        let tag = adapter_tag().ok_or_else(|| {
            "vendor/tehas-adapter.pin names no tag to run the adapter hosts from".to_owned()
        })?;
        let at = format!("{ADAPTER_LIB}/adapter/{tag}");
        steps.extend([
            exec(
                "clear the adapter hosts' program",
                &["rm", "-rf", "--", &at],
            )?,
            exec(
                "make the folder of the adapter hosts' programs",
                &[
                    "install",
                    "-d",
                    "-m",
                    "0755",
                    "-o",
                    "root",
                    "-g",
                    "root",
                    &format!("{ADAPTER_LIB}/adapter"),
                ],
            )?,
            machine::push(
                "push the adapter hosts' program",
                ON,
                &c.adapters.join(tag),
                &format!("{ADAPTER_LIB}/adapter/"),
            )?,
            exec(
                "keep the adapter hosts' program root's",
                &["chown", "-R", "root:root", "--", &at],
            )?,
            exec(
                "let every row's user read the adapter hosts' program, and nobody write in it",
                &["chmod", "-R", "a+rX,a-w,ug-s", &at],
            )?,
            // What is no data is a program, as the host's own folder has it.
            exec(
                "let every row's user start the programs in it",
                &[
                    "find", &at, "-type", "f", "!", "-name", "*.wasm", "!", "-name", "*.json",
                    "-exec", "chmod", "a+x", "{}", "+",
                ],
            )?,
        ]);
    }
    let skills = container_skills();
    // Those a repository put there before go first, so one it dropped, or
    // a repository the settings dropped, does not stay.
    for s in f
        .repo_skills
        .iter()
        .filter(|s| !skill_names().any(|n| n == *s))
    {
        steps.push(exec(
            &format!("clear the skill {s} of before"),
            &create::clear_cmd(&skills, s),
        )?);
    }
    // Before a repository's own are put there, one of the same name too.
    for s in SKILLS_GONE {
        steps.push(exec(
            &format!("clear the skill {s} of an earlier release"),
            &create::clear_cmd(&skills, s),
        )?);
    }
    steps.push(exec(
        "clear the other repositories' skills",
        &["rm", "-rf", "--", REPO_SKILLS],
    )?);
    if !c.repo_skills.is_empty() {
        steps.push(exec(
            "make the folder of the other repositories' skills, root's",
            &[
                "install",
                "-d",
                "-m",
                "0755",
                "-o",
                "root",
                "-g",
                "root",
                REPO_SKILLS,
            ],
        )?);
    }
    let repo_skill = |s: &str| c.repo_skills.iter().any(|r| r == s);
    for s in skill_names()
        .map(str::to_owned)
        .chain(c.repo_skills.clone())
    {
        let s = s.as_str();
        let (push, from) = (format!("push the skill {s}"), c.skills.join(s));
        // Cleared first, so a file a release removed does not stay.
        steps.push(exec(
            &format!("clear the skill {s}"),
            &create::clear_cmd(&skills, s),
        )?);
        if repo_skill(s) {
            // Read only to industry: root's, and no one may write it, so
            // nothing the millwright runs, an evolving skill's writer among
            // them, changes another repository's skill.
            let at = format!("{REPO_SKILLS}/{s}");
            steps.extend([
                machine::push(&push, ON, &from, &format!("{REPO_SKILLS}/"))?,
                exec(
                    &format!("keep the skill {s} root's"),
                    &["chown", "-R", "root:root", &at],
                )?,
                exec(
                    &format!("keep the skill {s} read only"),
                    &["chmod", "-R", "a-w", &at],
                )?,
                user_step(
                    &format!("name the skill {s} among {USER}'s"),
                    HOME,
                    &[],
                    &["ln", "-s", "-T", "--", &at, &format!("{skills}/{s}")],
                )?,
            ]);
        } else {
            steps.push(machine::push_as(
                &push,
                ON,
                USER,
                &from,
                &format!("{skills}/"),
            )?);
        }
    }
    // Cleared first, so a release with none leaves no other release's
    // commit, and a host with no skills repositories leaves no record of any.
    for (file, what) in [
        ("COMMIT", "the skills commit"),
        (settings::SKILL_REPOS_FILE, "the skills repositories"),
    ] {
        let at = format!("{skills}/{file}");
        steps.push(user_rm(&format!("clear {what}"), "-f", &[&at])?);
        if c.skills.join(file).is_file() {
            steps.push(machine::push_as(
                &format!("push {what}"),
                ON,
                USER,
                &c.skills.join(file),
                &format!("{skills}/"),
            )?);
        }
    }
    let (last, units): (Vec<&Put>, Vec<&Put>) =
        units.into_iter().partition(|p| program::is_last(p));
    // Before the units of those that stay are read, and before the fence.
    steps.extend(mills::shut(&c.shut)?);
    for p in units {
        steps.push(put(p)?);
    }
    steps.push(exec(
        "systemd: read the units",
        &systemd_argv_no_unit("daemon-reload", &[]),
    )?);
    // Before a session or an adapter host can start behind it.
    steps.extend(fence::load(&c.behind, c.bridge)?);
    steps.extend([
        exec(
            "pull the settings every five minutes",
            &systemd_argv("enable", &["--now"], "industry-workshop-pull.timer"),
        )?,
        // The workshop reads the settings from the clone when it starts, and the
        // timer can be five minutes behind what this run read. A pull that
        // fails is left to the timer: it is no reason to keep the workshop down.
        exec(
            "bring the settings clone up to date",
            &[
                "sh",
                "-c",
                "systemctl start industry-workshop-pull.service || true",
            ],
        )?,
        exec(
            "start the relay at boot",
            &systemd_argv("enable", &[], RELAY_UNIT),
        )?,
        exec(
            "start the relay with what was written",
            &systemd_argv("restart", &[], RELAY_UNIT),
        )?,
        // Before the agent's sessions start, with the workshop of before and
        // its sessions stopped, so the files are still.
        unless(
            exec(
                "stop the workshop to carry its sessions' records",
                &systemd_argv("stop", &[], WORKSHOP_UNIT),
            )?,
            ON,
            carried()?,
        ),
        unless(
            user_step(
                "hand the sessions' records of 2.1 to the agent's user",
                HOME,
                &[],
                &[
                    "sh",
                    "-c",
                    CARRY_HAND_SH,
                    "hand",
                    HANDOVER_DIR,
                    DATA_2_1,
                    CONFIG_2_1,
                ],
            )?,
            ON,
            carried()?,
        ),
        unless(
            step(
                "take the sessions' records of 2.1 as the agent's",
                ON,
                machine::as_user(
                    AGENT_USER,
                    AGENT_HOME,
                    &[("HOME", AGENT_HOME), ("USER", AGENT_USER)],
                    &[
                        "sh",
                        "-c",
                        CARRY_TAKE_SH,
                        "take",
                        HANDOVER_DIR,
                        AGENT_MEMORY_DIR,
                        AGENT_DATA,
                        AGENT_CONFIG,
                    ],
                )?,
                STEP_BOUND,
            )?,
            ON,
            carried()?,
        ),
        user_rm(
            "take away the records handed over",
            "-rf",
            &[
                &format!("{HANDOVER_DIR}/memory.db"),
                &format!("{HANDOVER_DIR}/memory.db-journal"),
                &format!("{HANDOVER_DIR}/pseudonyms.tsv"),
                &format!("{HANDOVER_DIR}/pseudonym.salt"),
                &format!("{HANDOVER_DIR}/approvals"),
            ],
        )?,
        // Last of the carry, in root's folder: the agent can not take the
        // mark away to have the workshop stopped and the carry run again.
        unless(
            put(&Put {
                path: CARRIED.to_owned(),
                owner: "root".to_owned(),
                mode: "0644",
                text: "carried\n".to_owned(),
            })?,
            ON,
            carried()?,
        ),
    ]);
    // Before a session starts, so that it finds its repositories open.
    steps.extend(hosts);
    steps.extend(mills::parts(c.mills)?);
    steps.extend(mills::listen(c.mills)?);
    steps.push(exec(
        "start the workshop at boot",
        &systemd_argv("enable", &[], WORKSHOP_UNIT),
    )?);
    if let Some(listen) = c.program {
        steps.extend(program::before_the_restart(listen, &last)?);
    } else {
        steps.push(program::stop_to_hand_over()?);
    }
    if c.lets_go {
        steps.push(program::switch_down()?);
    }
    steps.extend([
        // Restarted, not only started: a new program or secret is read
        // when serve starts. The sessions resume from the state.
        exec(
            "start the workshop with what was written",
            &systemd_argv("restart", &[], WORKSHOP_UNIT),
        )?,
        patrol_left_in_container()?,
        user_rm(
            "take away the token of 1.x's patrol",
            "-rf",
            &[&format!("{STATE}/patrol-gh")],
        )?,
        // After the restart too: until then a workshop of 2.1 writes them
        // again. The pull's token is in `pull-adapter` now. Delete this once
        // no 2.1 host remains.
        user_rm(
            "take away the gh logins of 2.1's agent and of its settings pull",
            "-rf",
            &[&format!("{STATE}/gh"), &format!("{STATE}/pull-gh")],
        )?,
    ]);
    // No adapter host lets these in any more.
    steps.extend(mills::keys_out(&c.gone)?);
    for user in c.gone.iter().filter(|user| *user != AGENT_USER) {
        steps.push(program::queue_out(user)?);
    }
    // Before the mark: a run whose program never answered is not applied.
    if let Some(listen) = c.program {
        steps.push(program::answers(listen.port())?);
    }
    if f.at_hosts {
        steps.push(put(&Put {
            path: APPLIED.to_owned(),
            owner: "root".to_owned(),
            mode: "0600",
            text: format!("{}\n", f.digest),
        })?);
        // Last, since the digest counts only with it.
        steps.push(put(&Put {
            path: APPLIED_BEFORE.to_owned(),
            owner: USER.to_owned(),
            mode: "0600",
            text: format!("{MOVED}\n"),
        })?);
    }
    Ok(steps)
}

/// Whether 2.1's records need no carry ([`CARRY_PROBE_SH`]).
fn carried() -> Built<Run> {
    root(&[
        "sh",
        "-c",
        CARRY_PROBE_SH,
        "carried",
        CARRIED,
        MEMORY_2_1,
        &format!("{DATA_2_1}/approvals"),
        &format!("{DATA_2_1}/pseudonyms.tsv"),
        &format!("{CONFIG_2_1}/pseudonym.salt"),
    ])
}

/// Whether the chat's sessions ran as one user until this run: the folder of
/// 2.2 with their keys is there, or the records of 2.1, whose sessions ran as
/// the workshop's own user, are still to be carried. No answer stops the run,
/// since the steps that come take away what tells it.
fn keys_were_shared<R: Runner>(r: &R) -> Built<bool> {
    let keys = format!("{AGENT_ROOT}/keys");
    let there = standing(r, &[&keys])?.ok_or_else(|| unknown_before(&keys))?;
    if !there.is_empty() {
        return Ok(true);
    }
    let asked = r.machines().exec(&Target::Service(ON), &carried()?);
    let ran = asked.map_err(|e| unknown_before(&e.to_string()))?;
    match ran.ended {
        Ended::Exit(0) => Ok(false),
        Ended::Exit(1) => Ok(true),
        _ => Err(unknown_before(&ran.failure())),
    }
}

fn unknown_before(why: &str) -> String {
    format!(
        "workshop's container did not answer whether its sessions had one user before: {why}: \
         run sudo industry workshop create again"
    )
}

/// Prints the names in each folder it is given that is there.
const NAMES_SH: &str = "set -eu; for d; do if [ -d \"$d\" ]; then ls -A1 -- \"$d\"; fi; done";

/// The names of the MCP keys that the container has held, one for each factory
/// that its chat has had: by the copies of the keys, and by the settings file
/// of each factory, which stays when an unset takes its key away. No release
/// takes either out when a factory leaves the settings. Asked while
/// [`keys_were_shared`].
fn keys_held<R: Runner>(r: &R) -> Built<BTreeSet<String>> {
    let keys = format!("{AGENT_ROOT}/keys");
    let ask = root(&["sh", "-c", NAMES_SH, "names", SECRETS, &keys, CONFIG_2_1])?;
    let asked = r.machines().exec(&Target::Service(ON), &ask);
    let ran = asked.map_err(|e| unknown_before(&e.to_string()))?;
    if !ran.ended.ok() {
        return Err(unknown_before(&ran.failure()));
    }
    let said = String::from_utf8_lossy(&ran.stdout);
    let of = |name: &str| match name.strip_suffix(".env") {
        Some(factory) => Some(settings::mcp_key_env(factory)),
        None => name
            .starts_with(&settings::mcp_key_env(""))
            .then(|| name.to_owned()),
    };
    Ok(said.lines().filter_map(of).collect())
}

/// The view copy of annex `annex`, kept on the host at `copy` (a folder
/// named for the annex), into the workshop's container by the push the
/// skills it keeps read only take (#2528): into [`ANNEX_VIEWS`], root's
/// and out of the reach of the workshop's user, beside the copy there,
/// made root's and read only to everyone, then swapped in whole with its
/// set beside it, so the workshop never reads a half-written copy. The
/// workshop checks every file against that set on every serve, never
/// against the copy's own, so the copy is never trusted on its own.
pub(crate) fn annex_view_steps(annex: &str, copy: &Path) -> Built<Vec<Step>> {
    let beside = format!("{ANNEX_VIEWS}/.{annex}.new");
    Ok(vec![
        exec(
            "make the folder of the annexes' view copies, root's",
            &[
                "install",
                "-d",
                "-m",
                "0755",
                "-o",
                "root",
                "-g",
                "root",
                ANNEX_VIEWS,
            ],
        )?,
        exec(
            &format!("clear what is beside {annex}'s view copy"),
            &["rm", "-rf", "--", &beside],
        )?,
        exec(
            &format!("make the folder beside {annex}'s view copy"),
            &[
                "install", "-d", "-m", "0755", "-o", "root", "-g", "root", &beside,
            ],
        )?,
        machine::push(
            &format!("push {annex}'s view copy"),
            ON,
            copy,
            &format!("{beside}/"),
        )?,
        exec(
            &format!("keep {annex}'s view copy root's"),
            &["chown", "-R", "root:root", "--", &beside],
        )?,
        exec(
            &format!("keep {annex}'s view copy read only"),
            &["chmod", "-R", "a-w", "--", &beside],
        )?,
        exec(
            &format!("swap in {annex}'s view copy"),
            &[
                "sh",
                "-c",
                ANNEX_VIEW_SWAP,
                "sh",
                ANNEX_VIEWS,
                annex,
                &format!("{annex}{ANNEX_VIEW_SET}"),
            ],
        )?,
    ])
}

/// The directory with `industry.toml` in the workshop's settings clone
/// for the settings checkout `repo`: the clone itself, or the directory
/// in it at the checkout's own place in its repository. Git is asked as
/// the industry user, whose checkout it is (#2357).
pub(crate) fn settings_in_clone<R: Runner>(r: &R, repo: &Path) -> Result<String, Stop> {
    let repo_s = repo.display().to_string();
    let words = provision::host_as_user(
        HOST_USER,
        &strings(&git_argv(&["-C", &repo_s, "rev-parse", "--show-prefix"])),
    );
    let prefix = asked(r, words.program, &words.args)
        .ok_or_else(|| Stop::Settings(format!("{repo_s}: not a git checkout")))?;
    let prefix = prefix.trim_end_matches('/');
    if prefix.split('/').any(|p| p == ".." || p == ".") || prefix.contains([' ', '\n']) {
        return Err(Stop::Settings(format!(
            "{repo_s}: the settings directory {prefix:?} cannot be named in the container"
        )));
    }
    Ok(if prefix.is_empty() {
        CLONE.to_owned()
    } else {
        format!("{CLONE}/{prefix}")
    })
}

/// The tag the workshop's settings clone pins annex `annex` at now, read
/// from the clone's `industry.toml` in the workshop's container, the file
/// the workshop's view site reads at serve time (#2528); None when it pins
/// none. `dir` is [`settings_in_clone`]'s; `settings` is the tree the run
/// read its settings from, whose first file [`settings::workshop_files`]
/// names is the industry file, so its name is the settings' own. Err when
/// the file cannot be read or its pins parsed.
pub(crate) fn clone_pin<R: Runner>(
    r: &R,
    settings: &Path,
    dir: &str,
    annex: &str,
) -> Result<Option<String>, String> {
    let name = settings::workshop_files(settings, std::iter::empty::<(&str, &Path)>())?
        .into_iter()
        .next()
        .map(|(name, _)| name)
        .ok_or("the settings name no industry file")?;
    let file = format!("{dir}/{name}");
    let run = root(&["cat", "--", &file])?;
    let text = machine::asked(r, ON, &run).ok_or_else(|| format!("{file} cannot be read"))?;
    let pins = settings::view::annex::pins(&text)?;
    Ok(pins.get(annex).cloned())
}

/// The workshop's settings clone brought up to date after a view copy is
/// swapped in (#2528): the workshop serves a copy only while its set names
/// the tag the clone's `industry.toml` pins now. The pull brings the clone
/// to its merged default branch, which need not pin the tag the run
/// vouched for, so the apply reads the clone's pin after it
/// ([`clone_pin`]): the copy is served at once, with no restart, only when
/// the clone pins that tag. The pull timer's own unit, so the clone is
/// pulled as it always is.
pub(crate) fn annex_view_pull_steps() -> Built<Vec<Step>> {
    Ok(vec![exec(
        "bring the workshop's settings clone up to date",
        &systemd_argv("start", &[], "industry-workshop-pull.service"),
    )?])
}

/// The swap of a view copy written beside: the old set gone first, so
/// nothing is served meanwhile; the old copy out of the way, the new one
/// in its place by a rename; its set copied beside it, read only, and
/// renamed in last of all; then the old copy gone. `$1` is
/// [`ANNEX_VIEWS`], `$2` the annex and `$3` its set's name, the annex's
/// with [`ANNEX_VIEW_SET`] after it, never a part of the script.
const ANNEX_VIEW_SWAP: &str = "set -e; cd -- \"$1\"; rm -f -- \"$3\" \".$3.new\"; \
     rm -rf -- \".$2.old\"; \
     if [ -e \"$2\" ] || [ -L \"$2\" ]; then mv -T -- \"$2\" \".$2.old\"; fi; \
     mv -T -- \".$2.new/$2\" \"$2\"; cp -- \"$2/vouched.json\" \".$3.new\"; \
     chmod 0444 -- \".$3.new\"; mv -T -- \".$3.new\" \"$3\"; \
     rm -rf -- \".$2.old\" \".$2.new\"";

/// Every path of annex `annex`'s view copy in the workshop's container,
/// its set first, then the copy and what a broken run left beside them
/// (#2528).
pub(crate) fn annex_view_paths(annex: &str) -> [String; 5] {
    [
        format!("{ANNEX_VIEWS}/{annex}{ANNEX_VIEW_SET}"),
        format!("{ANNEX_VIEWS}/.{annex}{ANNEX_VIEW_SET}.new"),
        format!("{ANNEX_VIEWS}/{annex}"),
        format!("{ANNEX_VIEWS}/.{annex}.new"),
        format!("{ANNEX_VIEWS}/.{annex}.old"),
    ]
}

/// Annex `annex`'s view copy taken out of the running workshop's
/// container, its set first, so nothing of it is served from that moment,
/// with what a broken run left beside it (#2528).
pub(crate) fn annex_view_clear_steps(annex: &str) -> Built<Vec<Step>> {
    let mut rm = vec!["rm".to_owned(), "-rf".to_owned(), "--".to_owned()];
    rm.extend(annex_view_paths(annex));
    let rm: Vec<&str> = rm.iter().map(String::as_str).collect();
    Ok(vec![exec(&format!("take {annex}'s view copy away"), &rm)?])
}

/// The scan user 1.x's night guard made in the workshop's container.
const PATROL_SCAN: &str = "patrol-scan";

/// What 1.x's night guard left in the workshop's container, which 2.0 has
/// no use for: its sudoers rule and the copy a run left beside it,
/// `industry-patrol`, its folder, and the scan user with its home and group.
/// The patrol's token directory, the workshop user's, goes in a step of its
/// own. Both run after the workshop's restart: until then a 1.x workshop
/// renews the patrol's token and writes the directory again. So the sudoers
/// rule and the 1.x program also stay until just after the restart, a few
/// seconds that 1.x itself already had. Each
/// part is skipped when it is not there, so a
/// container that never ran 1.x passes. Delete this and
/// [`patrol_left_on_host`] once no 1.x host remains.
fn patrol_left_in_container() -> Built<Step> {
    let paths = [
        "/etc/sudoers.d/industry-patrol",
        "/etc/sudoers.d/.industry-patrol.new",
        "/usr/local/bin/industry-patrol",
        "/var/lib/industry-patrol",
        "/var/lib/patrol-scan",
    ]
    .join(" ");
    exec(
        "take away what 1.x's patrol left in the container",
        &[
            "sh",
            "-c",
            &format!(
                "rm -rf -- {paths} \
                 && if id -u {PATROL_SCAN} >/dev/null 2>&1; then userdel {PATROL_SCAN}; fi \
                 && if getent group {PATROL_SCAN} >/dev/null; then groupdel {PATROL_SCAN}; fi"
            ),
        ],
    )
}

/// 1.x's `industry-patrol` on the host, and the `.prev` an upgrade kept of
/// it. Delete this once no 1.x host remains.
fn patrol_left_on_host(bin: &Path) -> Step {
    let at = bin.join("industry-patrol");
    Step::new(
        "take away 1.x's industry-patrol on the host",
        "rm",
        strings(&[
            "-f",
            "--",
            &at.display().to_string(),
            &format!("{}.prev", at.display()),
        ]),
    )
}

/// The digest of everything [`workshop_steps`] writes after the gate's key: the
/// files, the programs and the skills, read from the host.
pub fn digest(c: &WorkshopMachine<'_>) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut part = |name: &str, bytes: &[u8]| {
        h.update(name.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    for p in &c.puts {
        part(
            &format!("{} {} {}", p.path, p.owner, p.mode),
            p.text.as_bytes(),
        );
    }
    for p in programs(c) {
        let path = c.bin.join(p);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        part(p, &bytes);
    }
    // The adapter hosts' programs: the host's pinned folder, which the run
    // pushes into the container whole. Its files join the digest under
    // their names beside the folder, so a host with a new adapter release
    // restarts the rows that run it. Absent the folder, nothing of the
    // kind is standing and nothing is claimed.
    let progs = &c.adapters;
    if progs.is_dir() {
        let mut tags = Vec::new();
        let at = progs.display().to_string();
        for e in std::fs::read_dir(progs).map_err(|e| format!("{at}: {e}"))? {
            let e = e.map_err(|e| format!("{at}: {e}"))?;
            let is_dir = e.file_type().map_err(|e| format!("{at}: {e}"))?.is_dir();
            if is_dir {
                tags.push(e.file_name().to_string_lossy().to_string());
            }
        }
        tags.sort();
        for tag in tags {
            let mut files = Vec::new();
            walk(&progs.join(&tag), &mut files)?;
            files.sort();
            for path in files {
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let rel = path.strip_prefix(progs).unwrap_or(&path);
                part(&rel.display().to_string(), &bytes);
            }
        }
    }
    if let Some(url) = c.url {
        part("[workshop] url", url.as_bytes());
    }
    for (name, bytes) in &c.start_settings {
        part(name, bytes);
    }
    for s in skill_names()
        .map(str::to_owned)
        .chain(c.repo_skills.iter().cloned())
    {
        let mut files = Vec::new();
        walk(&c.skills.join(&s), &mut files)?;
        files.sort();
        for path in files {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let rel = path.strip_prefix(c.skills).unwrap_or(&path);
            part(&rel.display().to_string(), &bytes);
        }
    }
    for file in ["COMMIT", settings::SKILL_REPOS_FILE] {
        if let Ok(bytes) = std::fs::read(c.skills.join(file)) {
            part(file, &bytes);
        }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let t = e
            .file_type()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        if t.is_dir() {
            walk(&e.path(), out)?;
        } else {
            out.push(e.path());
        }
    }
    Ok(())
}

/// An ed25519 public key, `ssh-ed25519 <base64>`, from a `.pub` line.
pub fn ed25519(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    let (kind, key) = (words.next()?, words.next()?);
    let base64 = key
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b));
    (kind == "ssh-ed25519" && base64 && key.len() > 16).then(|| format!("{kind} {key}"))
}

/// One word a secret may be: no space, no newline, nothing unprintable.
pub(crate) fn word(v: &str) -> bool {
    !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic())
}

/// The secrets the container gets, as (variable, file contents), checked.
/// Every problem names the variable, never its value.
fn workshop_secrets(
    tokens: &str,
    chat: &settings::Workshop,
    obeya: bool,
) -> Result<Vec<(String, String)>, Stop> {
    let mut problems = settings::refused_secrets(tokens);
    let mut out = Vec::new();
    let missing = |name: &str| format!("{name} is not in industry's secrets");
    // The app's key is the industry's. Its shape is checked by none here:
    // the check of a key the App signs with goes with the App itself. Both
    // spellings of the owner's name are read, the new one winning: where the
    // old one speaks it goes on as it stands, and a host with neither is a
    // fresh one, refused under the new name alone.
    let [new_key, old_key] = settings::AppSecret::Key.names();
    match value_of(tokens, new_key)
        .map(|v| (new_key, v))
        .or_else(|| value_of(tokens, old_key).map(|v| (old_key, v)))
    {
        None => problems.push(missing(new_key)),
        Some((name, v)) => out.push((name.to_owned(), v)),
    }
    let gateway = settings::gateway_key_env(settings::MILLWRIGHT);
    match value_of(tokens, &gateway) {
        None => problems.push(missing(&gateway)),
        Some(k) if k.len() < settings::GATEWAY_KEY_MIN || !word(&k) => problems.push(format!(
            "{gateway}: a gateway key is at least {} characters with no spaces",
            settings::GATEWAY_KEY_MIN
        )),
        Some(k) => out.push((gateway, k)),
    }
    // Nothing of the workshop is served without a GitHub sign-in, which needs
    // the App's client id and the url GitHub sends people back to. The secret
    // of the pair is the gateway's to hold: the workshop asks none and holds
    // none (I-P15b). Both spellings of the owner-held pair are read, the new
    // one winning: where the old one speaks it goes on with its notice, and a
    // host with neither is a fresh one, refused under the new name alone.
    let [new, old] = settings::AppSecret::ClientId.names();
    match value_of(tokens, new)
        .map(|v| (new, v))
        .or_else(|| value_of(tokens, old).map(|v| (old, v)))
    {
        None => problems.push(missing(new)),
        Some((name, v)) if !word(&v) => problems.push(format!("{name}: not one word")),
        Some((name, v)) => out.push((name.to_owned(), v)),
    }
    if chat.url.is_none() {
        problems.push(
            "industry.toml: [workshop] url is needed for the sign-in: it sends people back to <url>/auth/callback"
                .to_owned(),
        );
    }
    for f in &chat.factories {
        let name = settings::mcp_key_env(f);
        match value_of(tokens, &name) {
            None => problems.push(missing(&name)),
            Some(k) if !word(&k) => problems.push(format!("{name}: not one word")),
            Some(k) => out.push((name, k)),
        }
    }
    problems.extend(mills::equal_keys(tokens, &chat.factories));
    // With [annex.obeya], the workshop takes Obeya's calls with this key, and
    // refuses to start without it; `annex apply` gives Obeya the same.
    if obeya {
        let name = settings::view::annex::ANNEX_OBEYA_KEY;
        match value_of(tokens, name) {
            None => problems.push(missing(name)),
            Some(k) if k.len() < crate::service::KEY_MIN || !word(&k) => problems.push(format!(
                "{name}: Obeya's key is at least {} characters with no spaces",
                crate::service::KEY_MIN
            )),
            Some(k) => out.push((name.to_owned(), k)),
        }
    }
    // A sender's key goes to the workshop alone, which refuses to start without
    // it (spec 2026-11-01-chat-messages.md, "Senders").
    for sender in chat.senders.keys() {
        let name = settings::sender_key_env(sender);
        match value_of(tokens, &name) {
            None => problems.push(missing(&name)),
            Some(k) if !word(&k) => problems.push(format!("{name}: not one word")),
            Some(k) => out.push((name, k)),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(Stop::Settings(problems.join("\n")))
    }
}

/// Whether `name` is one of the sign-in secrets the service reads as root
/// from [`KEYS`] before it becomes [`USER`], under either spelling of the
/// App key's pair.
fn is_sign_in(name: &str) -> bool {
    sign_in_names().iter().any(|(_, n)| *n == name)
}

/// The files the container gets: the secrets, the gate's SSH settings,
/// pi's models, each factory's local settings for the skill, and git's
/// credential helper.
fn puts(
    secrets: Vec<(String, String)>,
    bridge: Ipv4Addr,
    host_key: &str,
    models: String,
    settings_dir: &str,
    mills: &[Mill],
) -> Result<Vec<Put>, Stop> {
    let own = mills::puts(mills, &models, &secrets);
    let mut out = Vec::new();
    for (name, value) in secrets {
        // The list of the copies says where each secret goes, and so what an
        // unset takes away: one that is not on it is not written.
        let given = Given::of(&name).ok_or_else(|| {
            Stop::Failed(format!(
                "{name}: the workshop's list of the secrets it is given has no place for it"
            ))
        })?;
        for (path, owner) in given.written(&name) {
            out.push(Put {
                path,
                owner: owner.to_owned(),
                mode: "0600",
                text: format!("{}\n", value.trim_end()),
            });
        }
    }
    out.push(Put {
        path: format!("{HOME}/.ssh/config"),
        owner: USER.to_owned(),
        mode: "0600",
        text: format!(
            "# Written by industry workshop create: the gate, the one command workshop\n\
             # may run on the host, as industry.\n\
             Host gate\n    HostName {bridge}\n    User {GATE_USER}\n    \
             IdentityFile {SECRETS}/{GATE_KEY}\n    IdentitiesOnly yes\n    BatchMode yes\n    \
             StrictHostKeyChecking yes\n    UserKnownHostsFile {HOME}/.ssh/known_hosts\n"
        ),
    });
    out.push(Put {
        path: format!("{HOME}/.ssh/known_hosts"),
        owner: USER.to_owned(),
        mode: "0644",
        text: format!("{bridge} {host_key}\n"),
    });
    // Every provider is at the relay, and no key is in this file. Each
    // factory's pi reads its own copy.
    out.extend(own);
    out.push(Put {
        path: format!("{HOME}/.pi/agent/models.json"),
        owner: USER.to_owned(),
        mode: "0600",
        text: models,
    });
    for f in mills.iter().map(|mill| &mill.factory) {
        out.push(Put {
            path: format!("{HOME}/.config/millwright/{f}.env"),
            owner: USER.to_owned(),
            mode: "0600",
            text: format!(
                "# Written by industry workshop create. Read after millwright.env, so a\n\
                 # value here wins.\n\
                 MW_SETTINGS_DIR={settings_dir}/factories/{f}\nMW_REACH=mcp\nMW_GATE=gate\n\
                 MW_MCP_KEY_FILE={SECRETS}/{key}\n",
                // Each factory names its own key, so a read of it from a
                // session the chat started for another factory, or from the
                // sweep, which clears what the chat exported, has one.
                key = settings::mcp_key_env(f),
            ),
        });
    }
    // The pull's unit asks it, also where the checkout stood and this run
    // asked no token.
    out.push(git_helper());
    Ok(out)
}

/// The settings file of factory `factory` for the agent's sessions of the
/// workshop, which the millwright skill's scripts read after the factory's
/// `millwright.env`: `shown` is the folder the agent's unit shows the
/// factories' settings in, `keys` the folder of the agent's own copies of
/// their keys. It holds no secret, only where the key is, and names no
/// gate: an agent's session holds none, and the empty value wins over one
/// the shared file might set.
pub fn agent_factory_env(factory: &str, shown: &str, keys: &str) -> String {
    format!(
        "# Written by industry workshop create for the agent's sessions. Read after\n\
         # millwright.env, so a value here wins.\n\
         MW_SETTINGS_DIR={shown}/{factory}\nMW_REACH=mcp\n\
         MW_MCP_KEY_FILE={keys}/{key}\nMW_GATE=\n",
        key = settings::mcp_key_env(factory),
    )
}

/// What a command on the host printed, trimmed, when it exited 0.
pub(crate) fn asked<R: Runner>(r: &R, program: &str, args: &[String]) -> Option<String> {
    r.ask(program, args)
        .ok()
        .filter(|o| o.ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// The skills from other repositories the container's own record names.
/// A container that does not answer has none to clear: the worst left is a
/// skill a repository dropped, never a skill lost.
fn repo_skills_before<R: Runner>(r: &R) -> Vec<String> {
    let at = format!("{}/{}", container_skills(), settings::SKILL_REPOS_FILE);
    machine::read(r, ON, &at)
        .ok()
        .flatten()
        .map(|text| settings::installed_skill_repos(&text))
        .unwrap_or_default()
        .into_iter()
        .flat_map(|r| r.skills)
        .collect()
}

/// The digest the container has applied: `None` when it has applied
/// nothing yet, when an unset took copies out since ([`UNSET`]), or when [`MOVED`] does not stand where it was left, as after
/// a run of an earlier release. A read that fails for any other reason stops
/// the verb, since taking it as "nothing applied" would push every file again
/// to a container that may well be live.
fn applied<R: Runner>(r: &R) -> Result<Option<String>, Stop> {
    let digest = machine::read(r, ON, APPLIED).map_err(|e| {
        Stop::Failed(format!(
            "workshop's container did not answer what it has applied ({APPLIED}): {e}"
        ))
    })?;
    if digest.as_deref().is_none_or(|d| d == UNSET) {
        return Ok(None);
    }
    let ask = ["sh", "-c", IS_LINE_SH, "sh", APPLIED_BEFORE, MOVED];
    let ask = as_user(HOME, &[], &ask).map_err(Stop::Failed)?;
    match machine::asked(r, ON, &ask).as_deref() {
        Some("yes") => Ok(digest),
        Some(_) => Ok(None),
        None => Err(Stop::Failed(format!(
            "workshop's container did not answer what stands at {APPLIED_BEFORE}"
        ))),
    }
}

/// Whether one of the [`SIGN_IN`] files stands in [`SECRETS`], under either
/// spelling of the App key's pair, a link that leads nowhere too, or the
/// name a put writes first. The service does not start beside one of them,
/// and neither belongs there: such a container has not applied what this run
/// would write, whatever its digest says. No answer stops the verb.
fn sign_in_in_secrets<R: Runner>(r: &R) -> Result<bool, Stop> {
    let names: Vec<String> = sign_in_names()
        .iter()
        .map(|(_, n)| format!("{SECRETS}/{n}"))
        .flat_map(|at| [cut(&at), at])
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    standing(r, &names)
        .map_err(Stop::Failed)?
        .map(|there| !there.is_empty())
        .ok_or_else(|| {
            Stop::Failed(format!(
                "workshop's container did not answer what stands in {SECRETS}"
            ))
        })
}

/// Which of `paths` stand in the container, a link that leads nowhere too:
/// None when it does not answer.
fn standing<R: Runner>(r: &R, paths: &[&str]) -> Built<Option<Vec<String>>> {
    let mut ask = vec![
        "sh",
        "-c",
        "for f; do if [ -e \"$f\" ] || [ -L \"$f\" ]; then echo \"$f\"; fi; done",
        "sh",
    ];
    ask.extend(paths);
    Ok(machine::asked(r, ON, &root(&ask)?).map(|there| there.lines().map(str::to_owned).collect()))
}

/// A path that can stand in the gate's command: absolute, with nothing that
/// ends sshd's `command="..."` or that sudoers reads as its own syntax.
fn plain_path(p: &Path) -> Result<String, Stop> {
    let s = p.display().to_string();
    let special = |c: char| c.is_whitespace() || "\"'\\,:=*?[]#!".contains(c);
    if p.is_absolute() && !s.contains(special) {
        Ok(s)
    } else {
        Err(Stop::Failed(format!(
            "{s}: the gate's command needs an absolute path with no space, quote or \
             sudoers character"
        )))
    }
}

/// The gate as the forced command runs it, as industry.
pub fn gate_command(industry: &Path, repo: &Path, state: &Path) -> Result<String, Stop> {
    Ok(format!(
        "{} millwright-gate --repo {} --state {}",
        plain_path(industry)?,
        plain_path(repo)?,
        plain_path(state)?
    ))
}

/// sshd runs the gate's forced command through the gate user's login shell,
/// so with nologin every `ssh gate` fails. It has a shell, so it must be in
/// no group but its own: incus-admin, say, is root on the host.
fn gate_user<R: Runner>(r: &R) -> Result<(), Stop> {
    let line = asked(r, "getent", &strings(&["passwd", GATE_USER])).unwrap_or_default();
    let shell = line
        .lines()
        .next()
        .and_then(|l| l.split(':').nth(6))
        .unwrap_or("");
    let none = shell.is_empty()
        || !shell.starts_with('/')
        || shell.ends_with("/nologin")
        || shell.ends_with("/false");
    if none {
        return Err(Stop::Settings(format!(
            "the {GATE_USER} user's shell is {shell:?}, and sshd runs the gate's command \
             through it; run sudo industry init, which makes it with {}",
            provision::layout::GATE_SHELL
        )));
    }
    let groups = asked(r, "id", &strings(&["-nG", GATE_USER])).unwrap_or_default();
    if groups.split_whitespace().collect::<Vec<_>>() != [GATE_USER] {
        return Err(Stop::Settings(format!(
            "the {GATE_USER} user is in the groups {groups:?}; it has a shell, so it must be \
             in its own group only, as init makes it"
        )));
    }
    Ok(())
}

/// A file as it is, empty when it is not there. One that is there and
/// cannot be read stops the run: it is not replaced unseen.
fn read_or_empty(p: &Path) -> Result<String, Stop> {
    match std::fs::read_to_string(p) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(Stop::Failed(format!("{}: {e}", p.display()))),
    }
}

/// Make the workshop's container or bring it up to date.
pub fn create<R: Runner>(
    r: &R,
    host: &FromHost<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    create_served_by(SERVED_BY, r, host, say)
}

/// What the host gives [`create`], all of it read under the container's lock,
/// which `keys` stands for.
pub struct FromHost<'a> {
    pub l: &'a Layout,
    /// The settings, loaded as root loads them
    /// ([`provision::layout::load_settings`]): the files the container starts
    /// with are read from the tree they were read from, root's copy.
    pub loaded: &'a provision::layout::Loaded,
    /// The settings checkout, as the gate names it.
    pub repo: &'a Path,
    /// The shared layer with millwright's over it.
    pub keys: Keys<'a>,
    pub skills: Skills<'a>,
    /// Whether the gate gets a new key pair, and the old one opens nothing.
    pub new_gate_key: bool,
}

/// [`create`], where `served_by` has the people's address. One run at a time:
/// two at once would each go by what it found, and one that gives the people's
/// address to the program and one that takes it away would mix. Where a run
/// that stops the workshop on its way ends with it stopped, its error says that.
pub fn create_served_by<R: Runner>(
    served_by: ServedBy,
    r: &R,
    host: &FromHost<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let mut cleared = program::Cleared::default();
    let mut on_the_way = false;
    create_all(served_by, r, host, &mut cleared, &mut on_the_way, say).map_err(|stop| {
        let mut also = String::new();
        if on_the_way {
            also.push_str(&format!("\n{}", annex_key::ON_THE_WAY));
        }
        if cleared.stopped && (workshop_is_down(r) || container_is_down(r)) {
            also.push_str(
                "\nthe workshop is stopped until a run of industry workshop create goes through",
            );
        }
        match stop {
            Stop::Settings(e) => Stop::Settings(format!("{e}{also}")),
            Stop::Failed(e) => Stop::Failed(format!("{e}{also}")),
        }
    })
}

/// The run of [`create_served_by`]. `cleared` says whether it stopped the
/// workshop on the way, and `on_the_way` whether the secrets have a new key of
/// Obeya's that the workshop is not known to have started with.
fn create_all<R: Runner>(
    served_by: ServedBy,
    r: &R,
    host: &FromHost<'_>,
    cleared: &mut program::Cleared,
    on_the_way: &mut bool,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let FromHost {
        l,
        loaded,
        repo,
        keys,
        skills,
        new_gate_key,
    } = *host;
    let Skills {
        dir: skills,
        installed,
    } = skills;
    let s = &loaded.settings;
    let repo_skills = repo_skill_names(installed);
    let chat = s
        .workshop
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [workshop]".to_owned()))?;
    let shared = crate::public_text::notes(r, s);
    shared.iter().for_each(|n| say(n));
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [gateway]".to_owned()))?;
    let (bridge, _) = settings::bridge::bridge(s).map_err(Stop::Settings)?;
    // The container's adapter hosts reach the host at the bridge alone, and
    // the host's own dial the address that is written here, whatever it is.
    let (_, _, heard) = settings::view::listener_of(s);
    if !heard.parse::<IpAddr>().is_ok_and(|at| at == bridge) {
        return Err(Stop::Settings(format!(
            "industry.toml: gateway adapter_listen is at {heard}, and the workshop's container \
             reaches the gateway at the bridge's address alone, so listen at {bridge}"
        )));
    }
    let settings::Backend::Incus { image, .. } = &s.backend;
    let tokens = keys.read()?;
    let secret_files = workshop_secrets(&tokens, chat, s.obeya_on())?;
    let mut mills = mills::mills(&chat.factories).map_err(Stop::Settings)?;
    let named = mills::chat_repos(s).map_err(Stop::Settings)?;
    mills::unreached(&mut mills, &named)
        .iter()
        .for_each(|line| say(line));
    gate_user(r)?;
    let tools = toolchain_of(toolchain::VENDORED)?;
    let arch = std::env::consts::ARCH;
    let pinned_for = |what: &str| {
        Stop::Failed(format!(
            "the factory pins {what} for x86_64 only, not {arch}; the workshop's container needs it"
        ))
    };
    let (node_url, node_sha) = tools.node_tarball(arch).ok_or_else(|| pinned_for("node"))?;
    let (bun_url, bun_sha) = tools.bun_zip(arch).ok_or_else(|| pinned_for("bun"))?;
    let models =
        settings::view::relay_models(&g.models, &format!("http://{RELAY_LISTEN}"), &chat.pool)
            .map_err(Stop::Settings)?;

    let bin = l.bin();
    let on = served_by == ServedBy::Program;
    if let Some(why) = annexes_unreached(served_by, s) {
        return Err(Stop::Settings(why));
    }
    for p in PROGRAMS.into_iter().chain(on.then_some(PROGRAM)) {
        if !bin.join(p).is_file() {
            return Err(Stop::Failed(format!(
                "{}: missing; the workshop's container runs it. {SHIPPED}",
                bin.join(p).display()
            )));
        }
    }
    for k in skill_names() {
        if !skills.join(k).join("SKILL.md").is_file() {
            return Err(Stop::Failed(format!(
                "{}: no SKILL.md; the workshop's container installs that skill. {SHIPPED}",
                skills.join(k).display()
            )));
        }
    }
    for k in &repo_skills {
        if !skills.join(k).join("SKILL.md").is_file() {
            return Err(Stop::Failed(format!(
                "{}: no SKILL.md, though {} names it a skill from another repository; \
                 sudo industry upgrade puts the skills repositories in place again",
                skills.join(k).display(),
                skills.join(settings::SKILL_REPOS_FILE).display()
            )));
        }
    }
    let host_key_file = l.host_key();
    let host_key = std::fs::read_to_string(&host_key_file)
        .ok()
        .and_then(|t| ed25519(&t))
        .ok_or_else(|| {
            Stop::Failed(format!(
                "{}: not the host's ed25519 key, which the container pins",
                host_key_file.display()
            ))
        })?;
    let settings_dir = settings_in_clone(r, repo)?;
    let settings_name = settings_repo_name(r, repo)?;
    let (_, origin) = git_origin()?;
    let gate_keys_at = l.gate_home().join(".ssh/authorized_keys");
    let industry_keys_at = l.home().join(".ssh/authorized_keys");
    let sudoers_at = l.sudoers_gate();
    let gate_keys_now = match new_gate_key {
        true => String::new(),
        false => read_or_empty(&gate_keys_at)?,
    };
    let industry_keys_now = read_or_empty(&industry_keys_at)?;
    let sudoers_now = read_or_empty(&sudoers_at)?;
    let gate_command = gate_command(&bin.join("industry"), repo, &l.state("loop"))?;
    let mut c = WorkshopMachine {
        image,
        tools: &tools,
        node: (&node_url, &node_sha),
        bun: (&bun_url, &bun_sha),
        bin: &bin,
        adapters: adapters_on_host(l),
        skills,
        repo_skills,
        gate_command,
        gate_keys: gate_keys_at,
        industry_keys: industry_keys_at,
        sudoers: sudoers_at,
        puts: puts(
            secret_files,
            bridge,
            &host_key,
            models,
            &settings_dir,
            &mills,
        )?,
        program: on.then_some(chat.listen),
        lets_go: false,
        url: chat.url.as_deref(),
        start_settings: settings::workshop_files(
            loaded.dir(),
            s.factories
                .iter()
                .map(|(name, f)| (name.as_str(), f.dir.as_path())),
        )
        .map_err(Stop::Settings)?,
        mills: &mills,
        shut: Vec::new(),
        gone: Vec::new(),
        behind: Vec::new(),
        bridge: bridge.into(),
    };

    // A run before this one may have ended between Caddy and the workshop. A
    // person reads it before the container starts, which may take long, and before
    // a workshop without its sockets stops: it answers nobody from there on.
    let was_down = on && program::annexes_unheard(r, l);
    if was_down {
        say(program::TURNS);
    }
    if on {
        program::stop_unhandled(r, &mut cleared.stopped, say)?;
    }
    forget_rows(r, l, s, say).map_err(Stop::Failed)?;
    let units = workshop_units(&settings_dir, &g.url, &origin, bridge.into(), &mills);
    c.puts.extend(units.into_iter().map(|(name, text)| Put {
        path: format!("/etc/systemd/system/{name}"),
        owner: "root".to_owned(),
        mode: "0644",
        text,
    }));
    c.puts
        .extend(program::puts(on.then_some(chat.listen), &mills));
    if on && let Some(why) = program::own_proxy(s, names_of_init(l).is_some()) {
        say(&why);
    }
    // A container that this run makes has nothing of the program.
    let may_have_it = !on && program::is_there(r)?;
    let [made, packages, rest] = container_steps(&c).map_err(Stop::Failed)?;
    run_steps(r, &made, say).map_err(Stop::Failed)?;
    run_steps(r, &packages, say).map_err(|e| {
        Stop::Failed(format!(
            "{e}: the workshop was not changed. Its network fence needs nftables, and nothing \
             starts there without it; put that right and run sudo industry workshop create again"
        ))
    })?;
    // Before anything goes by its address, or by a record.
    let names = s.factories.keys().map(String::as_str);
    crate::read::way_in(r, l, names, bridge, say).map_err(Stop::Failed)?;
    // Asked once the container runs: one that is stopped says of no user that
    // it is there. What was applied before is forgotten before a user is made
    // again, since the workshop knows its uid only from a start after that.
    let user_missing = on && !program::users_there(r);
    if user_missing {
        let forget = forget_applied().map_err(Stop::Failed)?;
        run_steps(r, &[forget], say).map_err(Stop::Failed)?;
    }
    let (names, shut) = fence::records(r, s, bridge.into());
    shut.iter().for_each(|line| say(line));
    // With the program in the address, these keep the annexes' port root's
    // before Caddy sends anybody there.
    run_steps(r, &rest, say).map_err(Stop::Failed)?;
    mills::apart(r, &mills).map_err(Stop::Failed)?;
    // From here on people's requests wait for the end of the run, or are
    // refused, so all that can come before it does.
    if may_have_it {
        program::clear(r, cleared, say)?;
        c.lets_go = cleared.held;
    }
    // Caddy sends the word from here on, and the workshop asks for it only
    // once these files are there and it starts again, which it may do by
    // itself at any moment after. The container runs by now, so the word it
    // holds can be read.
    // A workshop that this run hands its sockets answers people until then, and
    // the program's names wait for that: with them it gives everyone one
    // address, and nobody hears the annexes. Until then Caddy has the names of
    // now, also where a run before this one ended with the program's.
    let turns = on
        && names_of_init(l).is_some()
        && !program::is_handed(r).map_err(|why| {
            Stop::Failed(format!(
                "the workshop's container does not say whether the workshop has its sockets: \
                 {why}. Caddy was not changed; run sudo industry workshop create again"
            ))
        })?;
    let until_the_stop = if turns { ServedBy::Workshop } else { served_by };
    let word = names_served_by(until_the_stop, r, l, loaded, true, say)?;
    let lacks_word = word.as_ref().is_some_and(|w| w.lacks);
    let lacks_mark = word.as_ref().is_some_and(|w| !w.key_marked);
    c.puts.extend(word.map(|w| Put {
        path: format!("{SECRETS}/{}", settings::bridge::CALLER_WORD),
        owner: USER.to_owned(),
        mode: "0600",
        text: format!("{}\n", w.word),
    }));
    let industry = c.start_settings.first().ok_or_else(|| {
        Stop::Settings(format!(
            "{}: the settings name no industry file",
            repo.display()
        ))
    })?;
    let industry = format!("{settings_dir}/{}", industry.0);
    let checkout = settings_checkout(r, repo, &origin, &settings_name, &industry, say)?;
    if new_gate_key {
        run_steps(r, &no_gate_key(&c.gate_keys).map_err(Stop::Failed)?, say).map_err(|why| {
            Stop::Failed(format!(
                "{why}: the gate's old key still opens the gate until this is run again: sudo \
                 industry workshop create --new-gate-key"
            ))
        })?;
        say(&format!(
            "a connection to the gate that is open now goes on for up to an hour: sudo pkill -u \
             {GATE_USER} ends it"
        ));
    }
    rukas(r, &tools, say)?;
    let public = machine::read(r, ON, &format!("{SECRETS}/{GATE_KEY}.pub"))
        .ok()
        .flatten()
        .and_then(|t| ed25519(&t))
        .ok_or_else(|| {
            Stop::Failed("the gate's public key in the container is not an ed25519 key".to_owned())
        })?;
    // The adapter hosts of the container, in the order the machine's own
    // host code stands them outside: its users and certificates here, the
    // rows file and the units among the files and units below, and one
    // reload before any of them starts. The puts join the run only now,
    // before the digest, so the digest covers them and a change to a row
    // restarts what it speaks for.
    let mut applied = applied(r)?;
    let adapter = stand_adapter_hosts(r, l, s, repo, bridge, applied.is_some(), say)?;
    c.puts.extend(adapter.puts);
    let front = SocketAddr::from((bridge, port_site::FRONT_PORT));
    let relay = RELAY_LISTEN.parse().expect("the relay's own address");
    // Whether anything listens at the last is the forwarder's to say, and whom
    // it takes to a factory the factory's.
    let read = SocketAddr::from((bridge, provision::layout::READ_FORWARD_PORT));
    let to = vec![relay, front, read];
    let mut users: Vec<_> = mills.iter().map(|m| (m.user(), to.clone())).collect();
    let all = mills::users(r).map_err(Stop::Failed)?;
    let gone = mills::gone(&all, &mills);
    c.shut = mills::open(r, &gone).map_err(Stop::Failed)?;
    users.extend(gone.iter().map(|user| (user.clone(), Vec::new())));
    c.gone = gone;
    let listener = SocketAddr::from((bridge, adapter.port));
    // The user of a repository that left the settings reaches nothing either.
    let hosts = all.into_iter().filter(|u| is_adapter_user(u));
    let left: Vec<_> = hosts.filter(|u| !adapter.users.contains(u)).collect();
    users.extend(left.into_iter().map(|u| (u, Vec::new())));
    users.extend(adapter.users.into_iter().map(|u| (u, vec![listener])));
    c.behind = users.iter().map(|(u, _)| u.clone()).collect();
    let fenced = users.into_iter().map(|(user, to)| {
        let uid = fence::uid(r, &user)?;
        Ok(Fenced { user, uid, to })
    });
    let fenced: Vec<Fenced> = fenced.collect::<Built<_>>().map_err(Stop::Failed)?;
    c.puts.push(fence::file(&fenced));
    for mill in &mills {
        let own = names.iter().filter(|(factory, _)| *factory == mill.factory);
        let own: Vec<String> = own.map(|(_, name)| name.clone()).collect();
        let text = fence::hosts_with(r, bridge.into(), &own).map_err(Stop::Failed)?;
        c.puts.push(mills::shown_file(mill, mills::HOSTS, text));
    }
    // Caddy has run with its files of now since the names were written.
    let mut obeyas = annex_key::of(&tokens);
    if lacks_mark && annex_key::is_there(r, s).map_err(Stop::Failed)? {
        let new = annex_key::make_anew(l, keys, obeyas.as_deref(), on_the_way, say)?;
        for p in c.puts.iter_mut().filter(|p| annex_key::is_at(&p.path)) {
            p.text = format!("{new}\n");
        }
        obeyas = Some(new);
    }
    let digest = digest(&c).map_err(Stop::Failed)?;
    if applied.as_deref() == Some(digest.as_str()) && sign_in_in_secrets(r)? {
        say("workshop's secrets hold a sign-in file that belongs in root's folder");
        applied = None;
    }
    if user_missing {
        say("a user the workshop's sockets go by was not there: the workshop is started again");
        applied = None;
    }
    if on && applied.is_some() && workshop_is_down(r) {
        say("the workshop does not run: it is started again");
        applied = None;
    }
    if applied.as_deref() == Some(digest.as_str())
        && !fence::stands(r, &c.behind, c.bridge).map_err(Stop::Failed)?
    {
        say("the workshop's network fence does not hold");
        applied = None;
    }
    if applied.as_deref() == Some(digest.as_str()) {
        for factory in crate::chat_keys::copies_off(r, &mills, &tokens) {
            say(&format!(
                "the chat of {factory} does not have its factory's MCP key: all is applied again"
            ));
            applied = None;
        }
    }
    // Not in the digest: the rest of that file is the container's own.
    let all: Vec<String> = names.into_iter().map(|(_, name)| name).collect();
    if let Some(hosts) = fence::hosts(r, c.bridge, &all).map_err(Stop::Failed)? {
        c.puts.push(hosts);
        applied = None;
    }
    if lacks_word || turns {
        // A file is gone, whatever the record says.
        applied = None;
    }
    if checkout.moved {
        // The workshop reads the settings when it starts, and a record of
        // before does not say that it started on these.
        applied = None;
    }
    // The socket alone is started where its unit is there: the workshop and the
    // sessions of every other factory go on.
    let mut deaf = Vec::new();
    if applied.as_deref() == Some(digest.as_str()) {
        deaf = mills::deaf(r, &mills).map_err(Stop::Failed)?;
        let users: Vec<String> = deaf.iter().map(Mill::user).collect();
        let whole = mills::open(r, &users).map_err(Stop::Failed)?.len() == users.len();
        let cure = match whole {
            true => "its socket is started",
            false => "a unit is not there, so all is applied again",
        };
        for mill in &deaf {
            let factory = &mill.factory;
            say(&format!(
                "the chat of {factory} does not listen for its sessions: {cure}"
            ));
        }
        if !whole {
            applied = None;
            deaf.clear();
        }
    }
    let found = Found {
        gate_public: public,
        gate_keys: gate_keys_now,
        industry_keys: industry_keys_now,
        sudoers: sudoers_now,
        applied,
        digest,
        repo_skills: repo_skills_before(r),
        at_hosts: checkout.at_hosts,
    };
    match found.applied.as_deref() {
        Some(d) if d == found.digest => {
            say("workshop's files, programs and skills: already applied");
        }
        Some(_) => say("workshop's files, programs and skills: changed, applying them again"),
        None => say("workshop's files, programs and skills: none applied yet, applying them"),
    }
    // The adapter hosts go and come after the one reload of those steps,
    // the machine's own order: a row no longer spoken for is taken down and
    // cleared, a new row is enabled and started, and a row whose unit
    // changed under a host that stands is restarted. Empty when the machine
    // stands no rows, and on a run that changed nothing. The sockets that do
    // not listen come after them, as in a run that writes.
    let mut hosts = adapter.gone;
    hosts.extend(adapter.starts);
    hosts.extend(mills::listen(&deaf).map_err(Stop::Failed)?);
    let steps = workshop_steps(&c, &found, hosts).map_err(Stop::Failed)?;
    // Before any of those steps, since they take away the folder the keys were in
    // before, and carry the records of 2.1.
    if keys_were_shared(r).map_err(Stop::Failed)? {
        let held = keys_held(r).map_err(Stop::Failed)?;
        crate::chat_keys::keep(l, &chat.factories, &held, &tokens).map_err(Stop::Failed)?;
    }
    // Those of a run that writes stop the workshop, some before its restart:
    // for the records of 2.1, and to hand it its sockets.
    cleared.stopped |= on || found.applied.as_deref() != Some(found.digest.as_str());
    let steps = if turns {
        // The factories' parts of the memory are among these.
        let (before, after) = program::at_the_stop(steps);
        run_steps(r, &before, say).map_err(|why| Stop::Failed(mills::no_chat_yet(&mills, why)))?;
        if !was_down && !workshop_is_down(r) {
            say(program::TURNS);
        }
        // The workshop that runs is the one of before still.
        names_served_by(served_by, r, l, loaded, true, say).map_err(|stop| match stop {
            Stop::Settings(why) => Stop::Settings(mills::before_the_stop(&why)),
            Stop::Failed(why) => Stop::Failed(mills::before_the_stop(&why)),
        })?;
        after
    } else {
        steps
    };
    run_steps(r, &steps, say).map_err(|why| {
        Stop::Failed(program::with_last_words(r, mills::no_chat_yet(&mills, why)))
    })?;
    // The workshop goes by the key of now from here on, whether Obeya has it
    // yet or not.
    let mark = match std::mem::take(on_the_way) {
        true => crate::names::mark_the_key(r, l, say).map_err(annex_key::no_mark),
        false => Ok(()),
    };
    let given = match obeyas {
        Some(key) => annex_key::give(r, l, s, &key, say),
        None => Ok(()),
    };
    // After the restart: until then a workshop of 2.1 may run, which reads
    // its client secret when it starts.
    let taken = take_earlier(r, say);
    let failed = [mark, given, taken].into_iter().filter_map(Result::err);
    let failed: Vec<String> = failed.collect();
    match failed.is_empty() {
        true => Ok(()),
        false => Err(Stop::Failed(failed.join("\n"))),
    }
}

/// Caddy's names written again from the settings, so a site the settings
/// add or move is served. Caddy restarts where the record of its last start
/// ([`Layout::caddy_started`]) is not of these files and this word. Only on a
/// host init set up with names: elsewhere there is no Caddy of industry's to
/// change.
pub(crate) fn names_again<R: Runner>(
    r: &R,
    l: &Layout,
    held: &Alone,
    loaded: &provision::layout::Loaded,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    match names_of_init(l) {
        Some(domain) => crate::names::write(r, l, held, &domain, loaded, say).map(|_| ()),
        None => Ok(()),
    }
}

/// The suffix of the names `init` was told to give this host.
fn names_of_init(l: &Layout) -> Option<String> {
    provision::layout::load(l).ok().flatten()?.names
}

/// [`names_again`] for the run that gives `by` the people's address. Returns
/// the word the workshop is to know Caddy by, which a run that `gives` it hands
/// over after this.
fn names_served_by<R: Runner>(
    by: ServedBy,
    r: &R,
    l: &Layout,
    loaded: &provision::layout::Loaded,
    gives: bool,
    say: &mut impl FnMut(&str),
) -> Result<Option<crate::names::CallerWord>, Stop> {
    let Some(domain) = names_of_init(l) else {
        return Ok(None);
    };
    crate::names::write_for(by, r, l, &domain, loaded, gives, say).map(|(_, word)| word)
}

const WORKSHOP: [(&str, &str); 6] = [
    (
        WORKSHOP_UNIT,
        include_str!("../../../deploy/workshop/industry-workshop.service"),
    ),
    (
        RELAY_UNIT,
        include_str!("../../../deploy/workshop/industry-workshop-relay.service"),
    ),
    (
        "industry-workshop-pull.service",
        include_str!("../../../deploy/workshop/industry-workshop-pull.service"),
    ),
    (
        "industry-workshop-pull.timer",
        include_str!("../../../deploy/workshop/industry-workshop-pull.timer"),
    ),
    (
        fence::UNIT,
        include_str!("../../../deploy/workshop/industry-fence.service"),
    ),
    (
        "industry-workshop-relay.service.d/zzzz-relay.conf",
        include_str!("../../../deploy/workshop/zzzz-relay.conf"),
    ),
];

/// Whether `url` has an address and no name, so that nobody asks the resolver
/// for it.
fn at_an_address(url: &str) -> bool {
    let host = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = host.split('/').next().unwrap_or_default();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    host.parse::<SocketAddr>().is_ok() || bare.parse::<IpAddr>().is_ok()
}

/// The units inside the workshop's container, from `deploy/workshop/`, as (file
/// name, contents). `settings` is the directory with `industry.toml` in the
/// container's clone, the clone itself or a directory in it. `gateway` is
/// the gateway's URL, which the relay forwards to. `origin` is the one git
/// pulls from, whose credential its helper answers. `bridge` is the address a
/// session asks its fence at. Each of `mills` has units of its own.
pub fn workshop_units(
    settings: &str,
    gateway: &str,
    origin: &str,
    bridge: IpAddr,
    mills: &[Mill],
) -> Vec<(String, String)> {
    let hides = if at_an_address(gateway) {
        " -/run/systemd/resolve"
    } else {
        ""
    };
    let fill = |text: &str| {
        text.replace("@SETTINGS@", settings)
            .replace("@CLONE@", CLONE)
            .replace("@STATE@", STATE)
            .replace("@KEYS@", KEYS)
            .replace("@RELAY_USER@", RELAY_USER)
            .replace("@RELAY_LISTEN@", RELAY_LISTEN)
            .replace("@RELAY_KEY@", RELAY_KEY)
            .replace("@RELAY_HIDES@", hides)
            .replace("@GATEWAY@", gateway)
            .replace("@GIT_HELPER@", GIT_HELPER)
            .replace("@ORIGIN@", origin)
            .replace("@AGENT_SOCKET@", mills::SOCKET)
            .replace("@AGENT_ROOT@", AGENT_ROOT)
            .replace("@SHARED@", &format!("{HOME}/.pi/agent"))
            .replace("@PI_RUKAS@", PI_RUKAS)
            .replace("@AGENT_MEMORY@", mills::MEMORY)
            .replace("@RELAY_HOME@", RELAY_HOME)
            .replace("@BRIDGE@", &bridge.to_string())
            .replace("@USER@", USER)
    };
    WORKSHOP
        .iter()
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .chain(mills.iter().flat_map(|m| mills::units(m, settings, fill)))
        .collect()
}

// The adapter hosts of the workshop's container.
//
// The container runs its own: a Unix socket cannot cross into it with a
// peer uid that means anything, so every repository the workshop's
// programs reach has a host of its own inside, in the container's rows
// file, under users and units of the container's own. The shape is the
// machine's own host code's, outside: users and certificates first, the
// rows file whole and renamed, then the units and their drop-ins, one
// reload, and only then any start. A Unix socket and its peer and the
// gateway's name and port are taken from the machine's rows file, and the
// certificate making and the pin shape are provision's one copy, which the
// machine calls too: nothing is re-invented here. A row has one pin, that
// of the certificate that stands, where the machine keeps the pin of before
// for one run more in its own rows. The one thing written
// on the machine is the pin of each row in its rows file, which is how the
// gateway knows the container's certificates. The laws at the
// bottom of this file read the container's unit and drop-in against
// the machine's own files and refuse drift.
//
// The container's copy of the rows says its rows alone: the also list and
// the factories belong to the machine's file and stand in this one in no
// shape, and no key outside the listener and the rows does, which the
// read-back below refuses as strictly as the reader the hosts themselves
// use.

/// Where industry's own folder stands, as on the machine.
const INDUSTRY_ETC: &str = "/etc/industry";
/// Where one row's certificates stand, as they do on the machine.
const ADAPTER_ETC: &str = "/etc/industry/adapter";
/// The container's rows file, at the place the hosts read it from.
const ADAPTER_ROWS: &str = "/etc/industry/adapter/rows.json";
/// The folder holding each row's socket folder, as on the machine.
const TEHAS_HOME: &str = "/var/lib/tehas";
/// The folder holding each host's one-line record, as on the machine.
const ADAPTER_INSTANCES: &str = "/etc/tehas/instances";
/// Where a row's own files stand: the one line its record names.
const ADAPTER_STATE: &str = "/var/lib/industry/adapter";
/// Where the adapter hosts' programs stand, as on the machine.
const ADAPTER_LIB: &str = "/usr/local/lib/industry";
/// The drop-in beside each row's unit. The name sorts after the one the
/// image's own generator writes for every service, which undoes the
/// credentials and the four protections the unit asks for; a law at the
/// bottom holds the two names in that order.
const ADAPTER_DROPIN_NAME: &str = "zzzz-adapter.conf";
/// The container's own copy of the unit: the same lines as the machine's,
/// named from [`crate`]'s tree, a law below refuses any drift between them.
const ADAPTER_TEMPLATE: &str = include_str!("../../../deploy/workshop/industry-adapter@.service");
/// The container's own copy of the drop-in, with the same six lines the
/// machine's says, which a law below checks line for line against it.
const ADAPTER_DROPIN: &str = include_str!("../../../deploy/workshop/zzzz-adapter.conf");

/// The folder of the adapter hosts' programs on the host.
fn adapters_on_host(l: &Layout) -> PathBuf {
    l.root
        .join(ADAPTER_LIB.trim_start_matches('/'))
        .join("adapter")
}

/// The user the adapter host of the row `id` runs as.
pub fn adapter_user(id: &str) -> String {
    format!("tehas-ad-{id}")
}

/// Whether `name` is of the shape that [`adapter_user`] gives.
fn is_adapter_user(name: &str) -> bool {
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    name.strip_prefix("tehas-ad-")
        .is_some_and(|id| id.len() == 8 && id.bytes().all(hex))
}

fn adapter_unit_name(id: &str) -> String {
    format!("industry-adapter@{id}.service")
}

fn adapter_unit_path(id: &str) -> String {
    format!("/etc/systemd/system/{}", adapter_unit_name(id))
}

fn adapter_dropin_path(id: &str) -> String {
    format!("{}.d/{ADAPTER_DROPIN_NAME}", adapter_unit_path(id))
}

fn adapter_cert_dir(id: &str) -> String {
    format!("{ADAPTER_ETC}/{id}")
}

fn adapter_record_path(id: &str) -> String {
    format!("{ADAPTER_INSTANCES}/{id}")
}

fn adapter_instance_home(id: &str) -> String {
    format!("{ADAPTER_STATE}/{id}")
}

/// The id of a put that is one row's unit file: none for its drop-in, and
/// none for every other file. The id is eight lower case hex digits, the
/// shape the reader the hosts use refuses for anything else.
fn adapter_row_id(path: &str) -> Option<String> {
    let at = path
        .strip_prefix("/etc/systemd/system/industry-adapter@")?
        .strip_suffix(".service")?;
    is_row_id(at).then(|| at.to_owned())
}

/// The tag the release pins the adapter's files at, whose folder on the
/// host the rows are run from.
fn adapter_tag() -> Option<String> {
    include_str!("../../../vendor/tehas-adapter.pin")
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("tag "))
        .map(|l| l["tag ".len()..].trim().to_owned())
        .filter(|t| !t.is_empty() && !t.contains('/') && !t.contains(' '))
}

/// The host git may reach and its origin, as the release's vetted entry names
/// them.
fn git_origin() -> Result<(String, String), Stop> {
    let entry = provision::releases::vetted_entry().map_err(Stop::Failed)?;
    let (host, origin) = entry
        .git_origin()
        .ok_or_else(|| Stop::Failed(format!("{}: the entry names no git root", entry.name)))?;
    Ok((host.to_owned(), origin.to_owned()))
}

/// What git says to `words` of the settings checkout at `repo`, asked as the
/// industry user, whose checkout it is (#2357).
fn asked_of_checkout<R: Runner>(r: &R, repo: &Path, words: &[&str]) -> Option<String> {
    let at = repo.display().to_string();
    let all = [&["-C", at.as_str()], words].concat();
    let line = provision::host_as_user(HOST_USER, &strings(&git_argv(&all)));
    asked(r, line.program, &line.args)
}

/// What leaves the record of a whole `workshop create` where there is none
/// ([`create_did_not_end`]): a run of it, which leaves none while the
/// container's settings checkout is at another commit than the host's. That run
/// brings the container's forward, so the host's goes first.
pub fn what_leaves_the_record<R: Runner>(r: &R, l: &Layout) -> String {
    let head = git_argv(&["-C", CLONE, "rev-parse", "HEAD"]);
    let has = as_user(HOME, &[], &head).ok();
    let has = has.and_then(|ask| machine::asked(r, ON, &ask));
    let hosts = asked_of_checkout(r, &l.settings(), &["rev-parse", "HEAD"]);
    if has.is_some() && hosts.is_some() && has != hosts {
        return "A run leaves none while the settings checkout in the workshop's container is at \
                another commit than the host's. Push the commits that only one of them has, \
                then, if none runs now: sudo systemctl start industry-pull && sudo industry \
                workshop create"
            .to_owned();
    }
    "If none runs now, this makes one: sudo industry workshop create".to_owned()
}

/// The settings repository's name, `owner/name`, as its own remote says:
/// the same read the machine's init makes, asked of the checkout on the
/// host. An address anywhere but the host git may reach is refused, and not
/// shown: one may hold a password.
fn settings_repo_name<R: Runner>(r: &R, repo: &Path) -> Result<String, Stop> {
    let repo_s = repo.display();
    let url = asked_of_checkout(r, repo, &["remote", "get-url", "origin"]).ok_or_else(|| {
        Stop::Settings(format!("{repo_s}: no answer to git remote get-url origin"))
    })?;
    let (host, _) = git_origin()?;
    tehas_ports::remote_repo(&url, &host, Some(&format!("ssh.{host}")))
        .map(|name| name.as_str().to_owned())
        .ok_or_else(|| {
            Stop::Settings(format!(
                "{repo_s}: its origin is not the address of a repository on {host}, \
                 where the workshop's container gets the settings from"
            ))
        })
}

/// What standing the container's adapter hosts decided: the files the run
/// writes among its puts, and the steps that take rows no longer spoken
/// for down and clear them, and bring the new and the changed rows up
/// after the one reload.
struct AdapterHosts {
    puts: Vec<Put>,
    gone: Vec<Step>,
    starts: Vec<Step>,
    /// The hosts' users, and the port of the gateway's listener they reach.
    users: Vec<String>,
    port: u16,
}

/// The machine's rows file, as far as the container needs it: the listener
/// its hosts reach, name, port and pins. Its rows are read nowhere here.
#[derive(serde::Deserialize)]
struct MachineListener {
    name: String,
    port: u16,
    spki: Vec<String>,
}

#[derive(serde::Deserialize)]
struct MachineRows {
    listener: MachineListener,
}

/// Read the machine's rows file: none when the machine stands no adapter
/// rows at all, an error when the file is there and does not read or names
/// pins that are not pins. Fail closed: a container is never given rows
/// over a machine whose own file cannot be read.
fn machine_listener(l: &Layout) -> Result<Option<MachineListener>, String> {
    let path = l
        .root
        .join(ADAPTER_ETC.trim_start_matches('/'))
        .join("rows.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let file: MachineRows =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            for p in &file.listener.spki {
                if !is_hex64(p) {
                    return Err(format!(
                        "{}: the listener pin {p:?} is not sixty-four hex digits",
                        path.display()
                    ));
                }
            }
            Ok(Some(file.listener))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// One row of the container's file, and the pins its host dials by.
#[derive(Clone)]
struct ContainerRow {
    id: String,
    repository: String,
    spki: Vec<String>,
}

/// The listener as the container's file names it: the machine's name and
/// port and pins, and the one address the container can reach it at.
struct ContainerListener {
    name: String,
    port: u16,
    addresses: Vec<String>,
    spki: Vec<String>,
}

/// The container's rows file, rendered whole: the listener, and rows of
/// the workshop's place alone, each with what it dials by. The rows' units
/// dial by this file's listener pins, the same value [`container_adapter_unit`]
/// fills; each row entry keeps its own client pins. The keys the machine's
/// file once carried for the credential host are written in no shape here,
/// and [`reads_back`] refuses any key outside the listener and the rows.
fn render_container_rows(listener: &ContainerListener, rows: &[ContainerRow]) -> String {
    let doc = serde_json::json!({
        "api": 1,
        "listener": {
            "name": listener.name,
            "port": listener.port,
            "addresses": listener.addresses,
            "spki": listener.spki,
        },
        "rows": rows
            .iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.id,
                    "place": Place::Workshop.word(),
                    "repository": r.repository,
                    "spki": r.spki,
                })
            })
            .collect::<Vec<_>>(),
    });
    let mut text = serde_json::to_string_pretty(&doc).expect("its own document renders");
    text.push('\n');
    text
}

/// The rendered file read back through rules that refuse what the hosts'
/// own reader refuses, and more: an unknown key, another version, an id
/// that is not eight hex digits, a place that is not the workshop's, a
/// repository that is no owner/name, a pin that is not sixty-four hex
/// digits, an address that is no address. A file that does not read back
/// never goes into place.
fn reads_back(text: &str) -> Result<(), String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ReadRow {
        id: String,
        place: String,
        repository: String,
        spki: Vec<String>,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ReadListener {
        name: String,
        port: u16,
        addresses: Vec<String>,
        spki: Vec<String>,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ReadFile {
        api: u64,
        listener: ReadListener,
        rows: Vec<ReadRow>,
    }
    let file: ReadFile =
        serde_json::from_str(text).map_err(|e| format!("the rows as rendered: {e}"))?;
    if file.api != 1 {
        return Err(format!("the rows as rendered name api {}, not 1", file.api));
    }
    if file.listener.name.is_empty() || file.listener.port == 0 {
        return Err("the rows as rendered name no listener to reach".to_owned());
    }
    for p in &file.listener.spki {
        if !is_hex64(p) {
            return Err(format!(
                "the rows as render a listener pin {p:?} that is not a pin"
            ));
        }
    }
    for a in &file.listener.addresses {
        if a.parse::<std::net::IpAddr>().is_err() {
            return Err(format!(
                "the rows as render a listener address {a:?} that is no address"
            ));
        }
    }
    if file.listener.addresses.is_empty() {
        return Err("the rows as render a listener no host can reach".to_owned());
    }
    let mut ids: Vec<&str> = Vec::new();
    for (at, row) in file.rows.iter().enumerate() {
        if !is_row_id(&row.id) {
            return Err(format!(
                "the rows as render row {at} an id {:?} that is not eight hex digits",
                row.id
            ));
        }
        if row.place != Place::Workshop.word() {
            return Err(format!(
                "the rows as render row {at} the place {:?}, and this file speaks for the workshop's rows alone",
                row.place
            ));
        }
        if !queue::login::is_repo(&row.repository) {
            return Err(format!(
                "the rows as render row {at} the repository {:?}, which is no owner/name",
                row.repository
            ));
        }
        if ids.contains(&row.id.as_str()) {
            return Err(format!(
                "the rows as render row {at} twice over with the id {}",
                row.id
            ));
        }
        ids.push(row.id.as_str());
        for p in &row.spki {
            if !is_hex64(p) {
                return Err(format!(
                    "the rows as render row {at} a pin {p:?} that is not a pin"
                ));
            }
        }
    }
    Ok(())
}

/// The units of the adapter hosts the container's rows file names, each
/// with the step that stops and disables it, for a release that has no
/// adapter host: the way back to 2.1. `why` ends each step's words. The
/// units, the certificates and the rows stay, so a way up again starts
/// them as it found them. No rows file is no adapter host.
pub fn adapter_hosts_down<R: Runner>(r: &R, why: &str) -> Built<Vec<(String, Step)>> {
    let rows = old_row_pins(machine::read(r, ON, ADAPTER_ROWS)?.as_deref())?;
    rows.iter()
        .map(|(id, _)| {
            let unit = adapter_unit_name(id);
            let step = exec(
                &format!("stop and disable {unit} in the container: {why}"),
                &systemd_argv("disable", &["--now"], &unit),
            )?;
            Ok((unit, step))
        })
        .collect()
}

/// The pins the container's own file has now, per row. None when no file
/// stands yet; an error when one stands and does not read, which is a
/// reason to stop, not a reason to start over without pins.
fn old_row_pins(have: Option<&str>) -> Result<Vec<(String, Vec<String>)>, String> {
    #[derive(serde::Deserialize)]
    struct OldRow {
        id: String,
        #[serde(default)]
        spki: Vec<String>,
    }
    #[derive(serde::Deserialize)]
    struct OldRows {
        rows: Vec<OldRow>,
    }
    let Some(text) = have else {
        return Ok(Vec::new());
    };
    let file: OldRows = serde_json::from_str(text)
        .map_err(|e| format!("the rows the container has do not read: {e}"))?;
    file.rows
        .into_iter()
        .map(|r| {
            if !is_row_id(&r.id) {
                return Err(format!(
                    "the rows the container has name id {:?}, which is not eight hex digits",
                    r.id
                ));
            }
            for p in &r.spki {
                if !is_hex64(p) {
                    return Err(format!(
                        "the rows the container has name a pin {p:?} that is not a pin"
                    ));
                }
            }
            Ok((r.id, r.spki))
        })
        .collect()
}

/// One row's unit and its drop-in, from the container's own template: the
/// machine's listener, reached at the bridge address, its listener pins,
/// and nothing else, the marks filled in the order the machine's own render
/// fills them. The unit dials by the machine's listener pins, the same
/// value the container's rows file carries in its listener section; the
/// row's own client pins stand in its file entry alone. The host of the
/// settings repository's row is told so, as the machine's own is: it asks the
/// files reads and no other host does. The host of a repository that one
/// factory of the chat names is told the uid of that factory's sessions, and
/// binds them a socket in [`agent_dir`]; they open none of the five of the
/// workshop's. A repository of several factories, or of none, has no such
/// socket, and nor has the settings repository's row, from which the gateway
/// forwards nothing.
fn container_adapter_unit(
    id: &str,
    repo: &str,
    purpose: Purpose,
    tag: &str,
    uids: Uids,
    listener: &MachineListener,
    address: &str,
) -> Vec<(String, String)> {
    let host = if listener.port == 443 {
        listener.name.clone()
    } else {
        format!("{}:{}", listener.name, listener.port)
    };
    let (env, paths) = match (runs_the_agent(purpose), uids.agent) {
        (false, _) => (
            "Environment=TEHAS_ADAPTER_FOR=files\n".to_owned(),
            String::new(),
        ),
        (true, None) => (String::new(), String::new()),
        (true, Some(agent)) => (
            format!("Environment=TEHAS_ADAPTER_AGENT_UID={agent}\n"),
            format!("ReadWritePaths={}\n", agent_dir(id)),
        ),
    };
    let text = ADAPTER_TEMPLATE
        .replace("@REPO@", repo)
        .replace("@ID@", id)
        .replace("@LIB@", ADAPTER_LIB)
        .replace("@TAG@", tag)
        .replace("@UID@", &uids.login.to_string())
        .replace("@LISTENER@", &host)
        .replace("@PINS@", &listener.spki.join(" "))
        .replace("@LISTENER_ADDRESSES@", address)
        .replace("@EXTRA_ENV@\n", &env)
        .replace("@EXTRA_PATHS@\n", &paths);
    vec![
        (adapter_unit_path(id), text),
        (adapter_dropin_path(id), ADAPTER_DROPIN.replace("@ID@", id)),
    ]
}

/// Whether a row of this purpose gives the agent a socket: a project's and
/// one of the chat's verbs do. The gateway forwards nothing from a row that
/// is read for its files alone.
fn runs_the_agent(purpose: Purpose) -> bool {
    match purpose {
        Purpose::Project | Purpose::Verbs => true,
        Purpose::Settings | Purpose::Files => false,
    }
}

/// The two users a row's host admits: the workshop's, on the five sockets,
/// and that of one factory's sessions, where there is one, on its own.
#[derive(Clone, Copy)]
struct Uids {
    login: u32,
    agent: Option<u32>,
}

/// The question whether `path` is a folder of root's and no link.
fn is_roots_folder(path: &str) -> String {
    format!("test ! -L {path} && test -d {path} && test -O {path}")
}

/// `path` in the container as a folder of root's. A folder there is taken
/// back with what it holds, and a link or a file goes.
fn roots_folder(path: &str) -> Built<Step> {
    let make = format!(
        "{{ test ! -L {path} && test -d {path} || rm -f -- {path}; }} \
         && install -d -m 0755 -o root -g root {path}"
    );
    Ok(unless(
        exec(&format!("make {path}"), &["sh", "-c", &make])?,
        ON,
        root(&["sh", "-c", &is_roots_folder(path)])?,
    ))
}

/// The folder of the row `id`'s pair, root's and made by a create: what
/// else stands there goes with all it holds. [`ADAPTER_ETC`] is root's
/// before this is asked.
fn cert_folder(id: &str) -> Built<[Step; 2]> {
    let path = adapter_cert_dir(id);
    let stands = || root(&["sh", "-c", &is_roots_folder(&path)]);
    let clear = exec(
        &format!("clear {path}"),
        &create::clear_cmd(ADAPTER_ETC, id),
    )?;
    let make = exec(
        &format!("make {path}"),
        &[
            "install", "-d", "-m", "0755", "-o", "root", "-g", "root", &path,
        ],
    )?;
    Ok([unless(clear, ON, stands()?), unless(make, ON, stands()?)])
}

/// The folder of the agent's socket of the row `id`, beside its `sock`: the
/// host looks for it there by this name.
fn agent_dir(id: &str) -> String {
    format!("{TEHAS_HOME}/{id}/agent")
}

/// The steps that stand the rows' own ground in the container before any
/// file of theirs is written: the user, the certificates, the folders. The
/// sockets' group is the container's own user, the one whose programs
/// reach them, as the machine's group is its industry user.
///
/// Every row but the settings repository's has a folder for the agent's
/// socket. It is made here because the host may not make it, its
/// parent being root's, and because a unit that names a folder to write in
/// that is not there does not start. Others pass through it and list nothing.
fn adapter_stand_steps(rows: &[(Row, Option<Mill>)]) -> Built<Vec<Step>> {
    let mut steps = vec![
        roots_folder(INDUSTRY_ETC)?,
        roots_folder(ADAPTER_ETC)?,
        machine::dir_of(ON, "root", "root", ADAPTER_INSTANCES, "0755")?,
        machine::dir_of(ON, "root", "root", TEHAS_HOME, "0755")?,
    ];
    for (row, mill) in rows {
        let id = row.id.as_str();
        let user = adapter_user(id);
        let cert_dir = adapter_cert_dir(id);
        let cert = format!("{cert_dir}/client.pem");
        let key = format!("{cert_dir}/client.key");
        let [clear, make] = cert_folder(id)?;
        steps.extend([
            unless(
                exec(
                    "make the adapter host's user",
                    &[
                        "useradd",
                        "--system",
                        "--no-create-home",
                        "--home-dir",
                        "/nonexistent",
                        "--shell",
                        SHELL,
                        "--user-group",
                        &user,
                    ],
                )?,
                ON,
                root(&["id", "-u", &user])?,
            ),
            clear,
            make,
            unless(
                exec(
                    "make the adapter host's certificate",
                    // The gateway knows it by its pin alone. The name it
                    // carries is its host's user, for the question below.
                    &[
                        "sh",
                        "-c",
                        // Into files of this making alone.
                        &format!(
                            "rm -f -- {cert}.new {key}.new && {}",
                            cert_make(&cert, &key, id, "0600", None, Some(&user))
                        ),
                    ],
                )?,
                ON,
                // A pair that stands is kept when it has the name and is
                // root's, and is made anew with a new key when not.
                root(&[
                    "sh",
                    "-c",
                    &format!(
                        "test -O {cert} && test -O {key} && {}",
                        cert_probe(&cert, &key, Some(&user))
                    ),
                ])?,
            ),
            machine::dir_of(ON, "root", "root", &format!("{TEHAS_HOME}/{id}"), "0755")?,
            machine::dir_of(ON, &user, USER, &format!("{TEHAS_HOME}/{id}/sock"), "2750")?,
        ]);
        steps.push(agent_folder(id, &user, mill.as_ref())?);
        steps.push(machine::dir_of(
            ON,
            "root",
            "root",
            &format!("{}.d", adapter_unit_path(id)),
            "0755",
        )?);
    }
    Ok(steps)
}

/// The folder of the agent's socket of the row `id`, whose host runs as
/// `user`: its host's, passed through by the group of `mill`'s sessions alone.
/// Without `mill` it goes, with a socket an earlier run's host left in it.
fn agent_folder(id: &str, user: &str, mill: Option<&Mill>) -> Built<Step> {
    let at = agent_dir(id);
    let Some(mill) = mill else {
        let out = exec(&format!("take away {at}"), &["rm", "-rf", "--", &at])?;
        return Ok(unless(
            out,
            ON,
            root(&["sh", "-c", "test ! -e \"$1\"", "sh", &at])?,
        ));
    };
    let group = mill.user();
    let make = exec(
        &format!("make {at}, for the sessions of {}", mill.factory),
        &["install", "-d", "-m", "0710", "-o", user, "-g", &group, &at],
    )?;
    let stands = "test -d \"$1\" && test \"$(stat -c %U:%G:%a -- \"$1\")\" = \"$2\"";
    let want = format!("{user}:{group}:710");
    Ok(unless(
        make,
        ON,
        root(&["sh", "-c", stands, "sh", &at, &want])?,
    ))
}

/// The workshop's rows out of the machine's file where its container is gone:
/// the one that is made next has pins of its own. Another run may make it
/// once the question is answered, so only what was read before goes.
fn forget_rows<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let mut before = read_rows(l)?.map(|d| d.rows).unwrap_or_default();
    before.retain(|row| row.place == Place::Workshop.word());
    if before.is_empty() || !matches!(has_container(r), Ok(false)) {
        return Ok(());
    }
    say("the workshop's container is not there: the gateway forgets its certificates");
    change_rows(l, s, |standing| {
        let mut d = standing.ok_or("the machine's rows file is gone")?;
        d.rows.retain(|row| !before.contains(row));
        Ok(d)
    })
}

/// Stand the adapter hosts the workshop's container runs of its own, and
/// give back the files that put them in place. The rows are the settings'
/// own, of the workshop's place; the listener is the machine's file's, so
/// the two sides can never name the gateway apart; each row has the one pin
/// of the certificate that stands, in the machine's file and the container's.
/// No rows on the machine means no ask of any kind: the container is left
/// exactly as it stands, with a say naming what would stand both.
///
/// `finished` is whether the last run went to its end. One that did not may
/// have written files of a row it never started, so every row is started.
///
/// Last it writes the rows into the machine's file, where the gateway reads
/// whom it takes. The container gives one pin for a row and nothing else:
/// which rows there are, and whose, is read from the settings.
fn stand_adapter_hosts<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    repo: &Path,
    bridge: Ipv4Addr,
    finished: bool,
    say: &mut impl FnMut(&str),
) -> Result<AdapterHosts, Stop> {
    let Some(listener) = machine_listener(l).map_err(Stop::Failed)? else {
        say(
            "the machine stands no adapter rows, so the container gets none; \
             sudo industry init --units-only stands the machine's rows and these with them",
        );
        return Ok(AdapterHosts {
            puts: Vec::new(),
            gone: Vec::new(),
            starts: Vec::new(),
            users: Vec::new(),
            port: 0,
        });
    };
    let settings_name = settings_repo_name(r, repo)?;
    let want = workshop_rows(s, &settings_name, say).map_err(Stop::Settings)?;
    // Each with the one factory whose sessions it lets in.
    let named = mills::chat_repos(s).map_err(Stop::Settings)?;
    let of = |row: Row| match mills::who_names(&named, &row.repository)[..] {
        [one] if runs_the_agent(row.purpose) => (row, Some(Mill::of(one))),
        _ => (row, None),
    };
    let want: Vec<(Row, Option<Mill>)> = want.into_iter().map(of).collect();
    let tag = adapter_tag().ok_or_else(|| {
        Stop::Failed(
            "vendor/tehas-adapter.pin names no tag to run the adapter hosts from".to_owned(),
        )
    })?;
    if !adapters_on_host(l).join(&tag).is_dir() {
        return Err(Stop::Failed(format!(
            "{ADAPTER_LIB}/adapter/{tag}: missing; the workshop's container runs the adapter hosts \
             from it. {SHIPPED}"
        )));
    }
    let ids: Vec<String> = want.iter().map(|(x, _)| x.id.as_str().to_owned()).collect();
    let ground = adapter_stand_steps(&want).map_err(Stop::Failed)?;
    run_steps(r, &ground, say).map_err(Stop::Failed)?;
    let old = old_row_pins(
        machine::read(r, ON, ADAPTER_ROWS)
            .map_err(Stop::Failed)?
            .as_deref(),
    )
    .map_err(Stop::Failed)?;
    let uid_run = as_user(HOME, &[], &["id", "-u", USER]).map_err(Stop::Failed)?;
    let login_uid = machine::asked(r, ON, &uid_run)
        .and_then(|said| said.trim().parse().ok())
        .ok_or_else(|| Stop::Failed("the container did not answer its user's uid".to_owned()))?;
    let address = bridge.to_string();
    let mut puts = Vec::new();
    let mut rows = Vec::new();
    let mut starts = Vec::new();
    // The machine's own list of these rows, each with the one pin read now.
    let mut pinned: Vec<RowEntry> = Vec::new();
    // A row the settings no longer name is taken down and cleared whole:
    // the unit, its drop-in, the certificates, the sockets and the record.
    let mut gone = Vec::new();
    for (at, _) in &old {
        if ids.iter().any(|x| x == at) {
            continue;
        }
        let unit = adapter_unit_name(at);
        gone.push(
            exec(
                &format!("take the adapter host {unit} down: no row speaks for it any more"),
                &systemd_argv("disable", &["--now"], &unit),
            )
            .map_err(Stop::Failed)?,
        );
        gone.push(
            exec(
                &format!("clear the adapter host {at}"),
                &[
                    "sh",
                    "-c",
                    &format!(
                        "rm -rf -- {} {}.d {} {}/{at} {}",
                        adapter_unit_path(at),
                        adapter_unit_path(at),
                        adapter_cert_dir(at),
                        TEHAS_HOME,
                        adapter_record_path(at)
                    ),
                ],
            )
            .map_err(Stop::Failed)?,
        );
    }
    for (row, mill) in &want {
        let id = row.id.as_str();
        // Its user was made before any host is told its number.
        let agent = mill.as_ref().map(|m| fence::uid(r, &m.user()));
        let agent = agent.transpose().map_err(Stop::Failed)?;
        let cert = format!("{}/client.pem", adapter_cert_dir(id));
        let have = old
            .iter()
            .find(|(at, _)| at == id)
            .map(|(_, pins)| pins.clone())
            .unwrap_or_default();
        let pin_run = root(&["sh", "-c", &cert_pin(&cert)]).map_err(Stop::Failed)?;
        // Stopped here, the gateway's file and the container's are as they
        // were, and so is the pin this row had.
        let now = machine::asked(r, ON, &pin_run)
            .and_then(|said| pin_of(&said))
            .ok_or_else(|| {
                Stop::Failed(format!(
                    "{}: the container gave no pin of the certificate {cert}, so no row of the \
                     workshop was written; run sudo industry workshop create again",
                    row.repository
                ))
            })?;
        pinned.push(RowEntry {
            id: id.to_owned(),
            place: Place::Workshop.word().to_owned(),
            repository: row.repository.clone(),
            spki: vec![now.clone()],
        });
        rows.push(ContainerRow {
            id: id.to_owned(),
            repository: row.repository.clone(),
            spki: vec![now.clone()],
        });
        puts.push(Put {
            path: adapter_record_path(id),
            owner: "root".to_owned(),
            mode: "0644",
            text: format!("{}\n", adapter_instance_home(id)),
        });
        let files = container_adapter_unit(
            id,
            &row.repository,
            row.purpose,
            &tag,
            Uids {
                login: login_uid,
                agent,
            },
            &listener,
            &address,
        );
        // What a host was started by is its unit and its drop-in as they
        // stand: after a run that finished, a row whose files are the same
        // is left to run. The machine's own rule, that the row that changed
        // is the row touched, read from the container's own folder. A host
        // reads its certificate when it starts, so a new one restarts its
        // row too.
        let mut stands = finished && have.first() == Some(&now);
        for (path, text) in &files {
            // `read` gives the file trimmed.
            let now = machine::read(r, ON, path).map_err(Stop::Failed)?;
            stands &= now.as_deref() == Some(text.trim());
        }
        let unit = adapter_unit_name(id);
        // Nothing to write is no word that it runs, so systemd is asked.
        let runs = root(&systemd_argv("is-active", &["--quiet"], &unit)).map_err(Stop::Failed)?;
        if !stands || !machine::holds(r, ON, &runs) {
            starts.push(
                exec(
                    &format!("enable and start {unit}"),
                    &systemd_argv("enable", &["--now"], &unit),
                )
                .map_err(Stop::Failed)?,
            );
            // One that ran before runs on what it was started by.
            if !stands && old.iter().any(|(at, _)| at == id) {
                starts.push(
                    exec(
                        &format!("restart {unit} with what was written"),
                        &systemd_argv("restart", &[], &unit),
                    )
                    .map_err(Stop::Failed)?,
                );
            }
        }
        for (path, text) in files {
            puts.push(Put {
                path,
                owner: "root".to_owned(),
                mode: "0644",
                text,
            });
        }
    }
    let port = listener.port;
    let doc = ContainerListener {
        name: listener.name,
        port: listener.port,
        addresses: vec![address],
        spki: listener.spki,
    };
    let text = render_container_rows(&doc, &rows);
    reads_back(&text).map_err(Stop::Failed)?;
    // What the sessions of each factory are shown in that file's place.
    for (factory, repos) in &named {
        let own = |row: &&ContainerRow| {
            let named = |repo: &String| repo.eq_ignore_ascii_case(&row.repository);
            repos.iter().any(named)
        };
        let own: Vec<ContainerRow> = rows.iter().filter(own).cloned().collect();
        puts.push(mills::shown_file(
            &Mill::of(factory),
            mills::ROWS,
            render_container_rows(&doc, &own),
        ));
    }
    // Before any row starts. Every workshop row of the file goes, with the
    // pin of a container that was here before, and these come in its place.
    change_rows(l, s, |standing| {
        let mut d = standing
            .ok_or("the machine's rows file is gone; sudo industry init --units-only writes it")?;
        d.rows.retain(|x| x.place != Place::Workshop.word());
        d.rows.extend(pinned);
        Ok(d)
    })
    .map_err(Stop::Failed)?;
    puts.push(Put {
        path: ADAPTER_ROWS.to_owned(),
        owner: "root".to_owned(),
        mode: "0644",
        text,
    });
    Ok(AdapterHosts {
        puts,
        gone,
        starts,
        users: ids.iter().map(|id| adapter_user(id)).collect(),
        port,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A runner that answers every line with nothing and keeps each line
    /// the machine port gives it.
    #[derive(Default)]
    struct Lines(std::cell::RefCell<Vec<Vec<String>>>);

    impl Runner for Lines {
        fn ask(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
            let mut line = vec![program.to_owned()];
            line.extend(args.iter().cloned());
            self.0.borrow_mut().push(line);
            Ok(provision::Output {
                status: Some(0),
                ..provision::Output::default()
            })
        }

        fn run(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
            self.ask(program, args)
        }

        fn machines(&self) -> impl provision::Machines + '_ {
            provision::over_runner(self)
        }

        fn machine_host(&self) -> impl provision::MachineHost + '_ {
            provision::over_runner(self)
        }
    }

    /// The workshop's runs as its users go through the machine port: root
    /// starts the first program by its whole path, and the users'
    /// environment is set only after the switch.
    #[test]
    fn a_workshop_users_run_starts_its_root_program_by_whole_path() {
        use provision::Machines as _;
        let lines = Lines::default();
        let runs = [
            as_user(HOME, &[], &["id", "-u", USER]).unwrap(),
            machine::as_user(
                AGENT_USER,
                AGENT_HOME,
                &[("HOME", AGENT_HOME), ("USER", AGENT_USER)],
                &["true"],
            )
            .unwrap(),
        ];
        for run in &runs {
            let _ = lines.machines().exec(&provision::Target::Service(ON), run);
        }
        let seen = lines.0.borrow();
        assert_eq!(seen.len(), runs.len(), "{seen:?}");
        for argv in seen.iter() {
            let at = argv.iter().position(|w| w == "--").unwrap();
            assert!(argv[at + 1].starts_with('/'), "{argv:?}");
            assert!(!argv[..at].iter().any(|w| w == "--env"), "{argv:?}");
        }
    }

    /// The file's lines that mean something: no comments, no blanks.
    fn service_lines(text: &str) -> Vec<String> {
        text.lines()
            .map(str::to_owned)
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
            .collect()
    }

    /// The container's unit says what the machine's says, line for line
    /// but its own name and its own header: a fence, a credential line or
    /// a mark that drifts on either side is refused here.
    #[test]
    fn the_container_unit_says_what_the_machine_unit_says() {
        let same = |t: &str| {
            service_lines(t)
                .into_iter()
                .filter(|l| !l.starts_with("Description="))
                .collect::<Vec<_>>()
        };
        let machine = include_str!("../../../deploy/system/industry-adapter@.service");
        // The fence is the container's: on the machine the list of addresses
        // holds.
        let fence = [
            "After=industry-fence.service",
            "Wants=industry-fence.service",
            "ExecStartPre=/usr/local/bin/industry-workshop fence --refused @LISTENER_ADDRESSES@",
            "InaccessiblePaths=-/run/systemd/resolve -/run/dbus -/var/lib/industry-read",
        ];
        let (its, rest): (Vec<_>, Vec<_>) = same(ADAPTER_TEMPLATE)
            .into_iter()
            .partition(|l| fence.contains(&l.as_str()));
        assert_eq!(its, fence);
        // A host that the fence refuses tries again, more slowly.
        let rest: Vec<_> = rest
            .into_iter()
            .map(|l| match l.as_str() {
                "RestartSec=10" => "RestartSec=2".to_owned(),
                _ => l,
            })
            .collect();
        assert_eq!(
            same(machine),
            rest,
            "the container's unit and the machine's must say the same lines"
        );
    }

    /// The drop-in says the unit's own credentials and the four
    /// protections, nothing more and nothing less, and says the six the
    /// machine's own drop-in says: a line the unit does not say, or a
    /// sixth protection the drop-in invented, or a different name's six,
    /// is refused here.
    #[test]
    fn the_drop_in_re_says_the_units_six_and_nothing_else() {
        let lines = service_lines(ADAPTER_DROPIN);
        let at = lines
            .iter()
            .position(|l| l == "[Service]")
            .expect("the section");
        assert_eq!(at, 0, "the drop-in says nothing before the section");
        let said = &lines[at + 1..];
        assert_eq!(said.len(), 6, "the drop-in says six lines, no more");
        let machine = provision::layout::adapter_dropin("@ID@");
        let m_lines = service_lines(&machine);
        let m_at = m_lines
            .iter()
            .position(|l| l == "[Service]")
            .expect("the machine's section");
        assert_eq!(
            said,
            &m_lines[m_at + 1..],
            "the container's drop-in and the machine's say the same six"
        );
        let unit = service_lines(ADAPTER_TEMPLATE);
        for line in said {
            assert!(
                unit.iter().any(|u| u == line),
                "the drop-in says {line:?}, which the unit does not"
            );
        }
        assert!(
            said.iter()
                .any(|l| l.starts_with("LoadCredential=upstream-cert:")),
            "the certificate's credential must be re-said"
        );
        assert!(
            said.iter()
                .any(|l| l.starts_with("LoadCredential=upstream-key:")),
            "the key's credential must be re-said"
        );
    }

    /// The script on real files: the one line is told from every other
    /// thing that can stand at the path, a folder and a pipe that no one
    /// writes among them, and nothing of the file is said.
    #[test]
    fn one_line_is_told_from_all_else_that_can_stand_there() {
        use std::process::Command;
        let dir = testing::TestDir::new("workshop-is-line");
        let at = dir.join("applied");
        let says = || {
            let out = Command::new("sh")
                .args(["-c", IS_LINE_SH, "sh"])
                .arg(&at)
                .arg(MOVED)
                .output()
                .unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(says(), "no\n", "nothing there");
        for (text, want) in [
            (format!("{MOVED}\n"), "yes\n"),
            (String::new(), "no\n"),
            (MOVED.to_owned(), "no\n"),
            (format!("{MOVED}\n{MOVED}\n"), "no\n"),
            (format!("{}\n", "ab".repeat(32)), "no\n"),
            ("x".repeat(1 << 20), "no\n"),
        ] {
            std::fs::write(&at, &text).unwrap();
            assert_eq!(says(), want, "{:.80}", text);
        }
        std::fs::remove_file(&at).unwrap();
        std::fs::create_dir(&at).unwrap();
        assert_eq!(says(), "no\n", "a folder");
        std::fs::remove_dir(&at).unwrap();
        assert!(Command::new("mkfifo").arg(&at).status().unwrap().success());
        assert_eq!(says(), "no\n", "a pipe");
        // What an earlier release compares it with is a digest in hex.
        assert!(!is_hex64(MOVED));
        assert!(!is_hex64(UNSET));
    }

    /// The drop-in's name sorts after the one the image's own generator
    /// writes for every service, or the unit's lines would lose to it.
    #[test]
    fn the_drop_in_sorts_after_the_images_generator() {
        assert!(
            "zzz-lxc-service.conf" < ADAPTER_DROPIN_NAME,
            "{} sorts before the image's own drop-in and cannot undo it",
            ADAPTER_DROPIN_NAME
        );
    }

    /// The container's file says its rows alone: the keys the machine's
    /// file carries for the gateway and the credential host appear in no
    /// shape, every row speaks for the workshop's place, and the file
    /// reads back.
    #[test]
    fn the_container_rows_say_their_own_rows_alone() {
        let listener = ContainerListener {
            name: "adapter.industry.internal".to_owned(),
            port: 8481,
            addresses: vec!["192.0.2.1".to_owned()],
            spki: vec!["a".repeat(64)],
        };
        let rows = vec![
            ContainerRow {
                id: "1234abcd".to_owned(),
                repository: "acme/web".to_owned(),
                spki: vec!["b".repeat(64)],
            },
            ContainerRow {
                id: "deadbeef".to_owned(),
                repository: "acme/api".to_owned(),
                spki: Vec::new(),
            },
        ];
        let text = render_container_rows(&listener, &rows);
        reads_back(&text).expect("the file reads back");
        for key in ["credential", "client", "also", "factories"] {
            assert!(
                !text.contains(&format!("\"{key}\"")),
                "the container's file carries a {key} key, which is the machine's to say"
            );
        }
        assert!(
            text.contains(&format!("\"place\": \"{}\"", Place::Workshop.word())),
            "every row speaks for the workshop's place"
        );
    }

    /// A file that the hosts would refuse never goes into place: another
    /// version, a key the reader does not know, an id that is not eight
    /// hex digits, a place that is not the workshop's, an address that is
    /// no address, a pin that is not a pin.
    #[test]
    fn an_unreadable_rows_file_never_goes_into_place() {
        let good = r#"{"api":1,"listener":{"name":"adapter.industry.internal","port":8481,
            "addresses":["192.0.2.1"],"spki":["0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"]},
            "rows":[{"id":"1234abcd","place":"workshop","repository":"acme/web","spki":[]}]}"#;
        reads_back(good).expect("the good file reads");
        let cases: Vec<(String, &str)> = vec![
            (good.replace("\"api\":1", "\"api\":2"), "api"),
            (
                good.replace("\"rows\":[", "\"secrets\": true, \"rows\":["),
                "secrets",
            ),
            (good.replace("1234abcd", "ZZ34abcd"), "ZZ34abcd"),
            (good.replace("workshop", "host"), "host"),
            (good.replace("192.0.2.1", "192.0.2"), "192.0.2"),
            (
                good.replace(
                    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "0123",
                ),
                "0123",
            ),
            (
                good.replace("\"repository\":\"acme/web\"", "\"repository\":\"web\""),
                "web",
            ),
        ];
        for (text, what) in cases {
            let e = reads_back(&text).expect_err(&format!("{what:?} is refused"));
            assert!(!e.is_empty(), "{text:?} refused in empty words");
        }
        // The same file with a row twice over is refused too.
        let twice = good.replace(
            "\"rows\":[",
            "\"rows\":[{\"id\":\"1234abcd\",\"place\":\"workshop\",\"repository\":\"acme/other\",\"spki\":[]},",
        );
        assert!(reads_back(&twice).is_err(), "one id in two rows is refused");
        // And a file that says nothing of the listener is refused: the
        // hosts would have nothing to dial by.
        assert!(
            reads_back(r#"{"api":1,"rows":[]}"#).is_err(),
            "no listener is refused"
        );
    }

    /// A put names a row's unit by its id alone: not its drop-in, not
    /// another unit, not a name that walks out of the folder.
    #[test]
    fn a_row_unit_path_names_its_id_and_nothing_else() {
        assert_eq!(
            adapter_row_id("/etc/systemd/system/industry-adapter@1234abcd.service").as_deref(),
            Some("1234abcd")
        );
        assert_eq!(
            adapter_row_id(
                "/etc/systemd/system/industry-adapter@1234abcd.service.d/zzzz-adapter.conf"
            ),
            None
        );
        assert_eq!(
            adapter_row_id("/etc/systemd/system/industry-workshop.service"),
            None
        );
        assert_eq!(
            adapter_row_id("/etc/systemd/system/industry-adapter@ab/cd.service"),
            None
        );
        assert_eq!(
            adapter_record_path("1234abcd"),
            "/etc/tehas/instances/1234abcd"
        );
        assert_eq!(
            adapter_dropin_path("1234abcd"),
            "/etc/systemd/system/industry-adapter@1234abcd.service.d/zzzz-adapter.conf"
        );
    }

    /// The tag the rows run from comes from the pin the release ships, and
    /// is a name no path can hide in.
    #[test]
    fn the_tag_comes_from_the_pin_the_release_ships() {
        let tag = adapter_tag().expect("the release pins a tag to run from");
        assert!(tag.starts_with('v'), "{tag} is no release tag");
        assert!(!tag.contains('/') && !tag.contains(' ') && !tag.contains(".."));
    }

    /// The unit fills every mark: none of them survives the render, and
    /// the listener's name and port and the pins stand where the unit
    /// says them.
    #[test]
    fn a_filled_unit_keeps_no_mark() {
        let listener = MachineListener {
            name: "adapter.industry.internal".to_owned(),
            port: 8481,
            spki: vec!["c".repeat(64)],
        };
        let pins = listener.spki.clone();
        let files = container_adapter_unit(
            "1234abcd",
            "acme/web",
            Purpose::Project,
            "v2.2.0-alpha.2",
            Uids {
                login: 990,
                agent: Some(991),
            },
            &listener,
            "192.0.2.1",
        );
        assert_eq!(files.len(), 2, "the unit and its drop-in");
        for (_, text) in &files {
            for mark in [
                "@REPO@",
                "@ID@",
                "@LIB@",
                "@TAG@",
                "@UID@",
                "@LISTENER@",
                "@PINS@",
                "@LISTENER_ADDRESSES@",
                "@EXTRA_ENV@",
                "@EXTRA_PATHS@",
            ] {
                assert!(!text.contains(mark), "{mark} survives the fill");
            }
        }
        assert!(
            files[0]
                .1
                .contains("TEHAS_ADAPTER_UPSTREAM=https://adapter.industry.internal:8481")
        );
        assert!(
            files[0]
                .1
                .contains(&format!("TEHAS_ADAPTER_UPSTREAM_SPKI={}", pins[0]))
        );
        assert!(files[0].1.contains("IPAddressAllow=192.0.2.1"));
        assert!(
            files[1]
                .1
                .contains("/etc/industry/adapter/1234abcd/client.pem")
        );
    }

    /// The host of the settings repository's row is told what it is, in the
    /// one line the machine's own is told it in, and no other host is. Every
    /// other host is told of the agent, in two lines, and that one is not.
    #[test]
    fn the_settings_row_alone_says_it_is_the_settings_row() {
        let listener = MachineListener {
            name: "adapter.industry.internal".to_owned(),
            port: 8481,
            spki: vec!["c".repeat(64)],
        };
        let said = |purpose| {
            let files = container_adapter_unit(
                "1234abcd",
                "acme/settings",
                purpose,
                "v2.2.0-alpha.2",
                Uids {
                    login: 990,
                    agent: Some(991),
                },
                &listener,
                "192.0.2.1",
            );
            service_lines(&files[0].1)
        };
        let agent = [
            "ReadWritePaths=/var/lib/tehas/1234abcd/agent",
            "Environment=TEHAS_ADAPTER_AGENT_UID=991",
        ];
        let beside = |text: Vec<String>, lines: &[&str]| {
            let (its, rest): (Vec<_>, Vec<_>) =
                text.into_iter().partition(|l| lines.contains(&l.as_str()));
            assert_eq!(its, lines, "each line once");
            rest
        };
        let own = beside(
            said(Purpose::Settings),
            &["Environment=TEHAS_ADAPTER_FOR=files"],
        );
        let other = beside(said(Purpose::Project), &agent);
        assert_eq!(own, other, "the lines each host is told beside");
    }

    /// A row whose host is told no agent's uid binds no agent's socket: the
    /// settings repository's row names neither the uid nor the folder, so its
    /// host never binds one there.
    #[test]
    fn no_agent_uid_binds_no_agent_socket() {
        let listener = MachineListener {
            name: "adapter.industry.internal".to_owned(),
            port: 8481,
            spki: vec!["c".repeat(64)],
        };
        let files = container_adapter_unit(
            "1234abcd",
            "acme/settings",
            Purpose::Settings,
            "v2.2.0-alpha.2",
            Uids {
                login: 990,
                agent: Some(991),
            },
            &listener,
            "192.0.2.1",
        );
        for (path, text) in &files {
            assert!(!text.contains("AGENT_UID"), "{path}: {text}");
            assert!(!text.contains("/agent"), "{path}: {text}");
        }
    }

    /// The agent's unit says its two fences, and its drop-in, whose name
    /// sorts after the image's own, says them again: the image's undoes a
    /// unit's own lines, and the fence around pi rests on the first.
    #[test]
    fn a_unit_for_a_container_says_its_credentials_and_fences_twice() {
        let units = workshop_units(
            "/s",
            "http://192.0.2.1:8480",
            "https://example.invalid/s.git",
            IpAddr::from([192, 0, 2, 1]),
            &[Mill::of("acme-web")],
        );
        let text = |name: &str| {
            units
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, t)| service_lines(t))
                .unwrap_or_else(|| panic!("{name} is not among the units"))
        };
        let dropin = "industry-agent-96de3724@.service.d/zzzz-agent.conf";
        let name = dropin.rsplit('/').next().unwrap();
        assert!(
            "zzz-lxc-service.conf" < name,
            "{name} sorts before the image's"
        );
        for lines in [text("industry-agent-96de3724@.service"), text(dropin)] {
            for line in ["NoNewPrivileges=yes", "ProtectProc=invisible"] {
                assert!(lines.iter().any(|l| l == line), "{line}: {lines:#?}");
            }
        }
        // The adapter's drop-in says its credentials and four fences again.
        let adapter = service_lines(ADAPTER_DROPIN);
        for line in [
            "NoNewPrivileges=yes",
            "ProtectProc=invisible",
            "ProtectKernelTunables=yes",
            "ProtectControlGroups=yes",
        ] {
            assert!(adapter.iter().any(|l| l == line), "{line}");
        }
        assert_eq!(
            adapter
                .iter()
                .filter(|l| l.starts_with("LoadCredential="))
                .count(),
            2
        );
    }

    /// The container's unit dials by the machine's listener pins: the unit
    /// and the container's rows file carry one and the same value, a
    /// renewed listener standing new first with the old beside, and the row
    /// entry keeping its client pins.
    #[test]
    fn the_container_unit_dials_by_the_machines_listener_pins() {
        let listener = MachineListener {
            name: "adapter.industry.internal".to_owned(),
            port: 8481,
            // a renewed listener: the new pin first, the old one beside
            spki: vec!["a".repeat(64), "b".repeat(64)],
        };
        let files = container_adapter_unit(
            "1234abcd",
            "acme/web",
            Purpose::Project,
            "v2.2.0-alpha.2",
            Uids {
                login: 990,
                agent: Some(991),
            },
            &listener,
            "192.0.2.1",
        );
        let rows = vec![ContainerRow {
            id: "1234abcd".to_owned(),
            repository: "acme/web".to_owned(),
            spki: vec!["c".repeat(64)],
        }];
        let text = render_container_rows(
            &ContainerListener {
                name: listener.name.clone(),
                port: listener.port,
                addresses: vec!["192.0.2.1".to_owned()],
                spki: listener.spki.clone(),
            },
            &rows,
        );
        let doc: serde_json::Value = serde_json::from_str(&text).expect("its own document reads");
        let one = |list: &serde_json::Value| -> Vec<String> {
            list.as_array()
                .expect("a list")
                .iter()
                .map(|v| v.as_str().expect("a pin").to_owned())
                .collect()
        };
        assert_eq!(one(&doc["listener"]["spki"]), listener.spki);
        assert!(
            files[0].1.contains(&format!(
                "TEHAS_ADAPTER_UPSTREAM_SPKI={}",
                listener.spki.join(" ")
            )),
            "the unit does not dial by its own file's listener pins:\n{}",
            files[0].1
        );
        // the row entry keeps its client pin: not the listener's
        assert_eq!(one(&doc["rows"][0]["spki"]), ["c".repeat(64)]);
    }
}
