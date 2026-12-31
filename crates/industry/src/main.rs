//! The `industry` command: the loop that shares each pool between its
//! factories (spec, "The loop"); making, upgrading, draining, starting,
//! stopping and destroying a factory's machine; and changing the settings
//! files.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use industry_host::Op;
use industry_loop::tick::{Memory, tick};
use industry_loop::usage;
use net::now;
use provision::Incus;
use provision::layout::Loaded;
use provision::lifecycle;
use settings::{Backend, Settings};
use tokio::signal::unix::{SignalKind, signal};

// One literal, as the surface generator reads it: its label placeholders
// are filled where it is printed.
const USAGE: &str = "usage: industry loop --repo DIR --state DIR [--secrets DIR] [--once]
       industry status --state DIR [--records FILE] [--repo DIR] [--json | --line]
       industry queue check <factory> --repo DIR [--json]
       industry factory create <project> --repo DIR --secrets DIR [--project NAME]
       industry factory upgrade <project> --repo DIR --secrets DIR [--tag vX.Y.Z] [--no-drain]
       industry factory adopt <project> --repo DIR --from USER@HOST [--rehearse]
       industry factory drain|stop <project> --repo DIR [--reason TEXT]
       industry factory undrain|start <project> --repo DIR
       industry factory destroy <project> --repo DIR --delete-disk
       industry factory archive <project> --repo DIR
       industry factory grow --repo DIR
       industry factory add <project> --repo DIR --instance DIR --tag vX.Y.Z
                --pool NAME --size NAME [--priority high|normal|low]
                [--tokens-per-day N | --tokens-per-month N | --no-budget]
                [--app-id N --app-slug SLUG | --no-app]
       industry factory set <project> --repo DIR [--tag vX.Y.Z] [--pool NAME]
                [--size NAME] [--priority high|normal|low]
                [--tokens-per-day N | --tokens-per-month N | --no-budget]
                [--app-id N --app-slug SLUG | --no-app]
       industry pool set <name> --repo DIR [--ceiling N] [--max-wait SECONDS]
                [--tokens-per-day N | --tokens-per-month N | --no-budget]
       industry plugin list --repo DIR
       industry plugin disable <name> --repo DIR (--factory NAME... | --all)
       industry millwright --repo DIR --state DIR --secrets DIR
       industry om intake --repo DIR --state DIR --secrets DIR
       industry millwright-gate --repo DIR [--state DIR]
       industry disk guard --once --repo DIR --state DIR
       industry workshop create --repo DIR --secrets DIR [--skills DIR] [--new-gate-key]
       industry annex apply [NAME] --repo DIR --secrets DIR
       industry usage reconcile --from TIME --tokens N --repo DIR --state DIR

  loop            every 30 seconds, read each factory's status, decide each
                  pool and set the factories' limits. A factory whose own
                  files have a problem is refused and gets no limit, and its
                  cycles still count; the others go on. Industry's own
                  problems, or a refused factory this loop has not loaded
                  before, set no limit that turn; with --once they exit 78
  status          the pools and factories as the loop left them on its last
                  turn: what each is allowed and why. With --records, the
                  gateway's token totals per factory, pool and model for
                  today and this hour. With --line, only the line's record
                  of each factory's last millwright pass, as one Markdown
                  table. The parts' view lists the workshop's list poll
                  wrote come beside the snapshot, read from the workshop's
                  own state on the machine port: --repo names the settings
                  to read them against, none named the host's own
  queue check     what holds the factory's queue, from the report of the
                  workshop's last sync: that the factory is paused; each issue
                  that only a person can free and that holds others, with
                  those; for issues that wait on each other, a circle and
                  the one link that a person has to cut; the links that the
                  workshop takes back by itself, and those that the code
                  host refused to take back. It only reads. Exit 0: no dead
                  ends, which is not that an issue can start: the factory can
                  be paused, and an issue that waits for a person and holds
                  no other is no dead end. 1: dead ends. 2: not read, also when
                  there is no report or it is over 10 minutes old. --json
                  prints it for a program (api/queue-check.schema.json)
  factory create  make the factory's machine, or bring it up to date: the
                  container, tehas from its signed release at the factory's
                  tag (or from a checkout, with [backend] platform), its
                  instance directory and tokens, then tehas setup. The
                  release's console checks instance.env as pushed before
                  any instance file is, and a value it refuses stops the
                  create with its reason; a release without the feature
                  settings-rules is refused, and so is a tag older than
                  tehas v1.0.0 or than the release the factory
                  runs, with 78, and one newer than the tehas industry
                  carries, unless the factory runs it already or it is a
                  later patch of that minor whose package fits. What
                  [machine] in factory.toml names goes on the machine too, and
                  the edge router starts where its timers are enabled. When
                  install.sh --check does not pass, the release's
                  bootstrap.sh user runs before it is checked again. The
                  follow-ups the install recorded run before that last
                  check (tehas update --pending). Safe to run again. While
                  a create or an upgrade of the same factory runs, a second
                  one of either changes nothing and exits 75
  factory upgrade move the factory to the newest release it names when it
                  runs the tag in its factory.toml and says it is behind, or
                  else to that tag: drain, factory archive when industry.toml has
                  [archive] (a run that fails stops the upgrade before the
                  move), tehas update --to that tag (or a checkout at it put
                  in place), install again, check the tag, undrain. A factory drained before stays drained, and
                  one that fails stays drained. A newer release, and --tag
                  vX.Y.Z, write that tag into
                  factories/<project>/factory.toml first, and the machine
                  then follows the file: a --tag that is not a release tag,
                  and a factory.toml with changes that are not committed,
                  other than that tag, exit 78 before anything is
                  written, and the new tag is left for you to commit and
                  open a pull request for. A move to a tehas newer than
                  the one industry carries exits 78 and changes nothing:
                  industry upgrade comes first. A later patch of the final
                  that industry carries is taken where its package has the
                  same plugin lists and needs no later industry. At the release it runs
                  already the factory is not moved, and an install that
                  did not finish is finished. --no-drain,
                  for a release only, skips the drain, the undrain and the
                  install: just the archive, tehas update --to and the tag
                  check, any limit left as it is. Instance or token changes
                  then need factory create. While the vendored kit's words
                  list adapter-upstream, --no-drain exits 64 before the
                  machine is asked: run the upgrade without it
  factory adopt   move a standalone tehas factory into the machine create
                  made: stop the machine's timers and paths (a running
                  cycle is not stopped), then pipe tehas state pack on the
                  source (--from, reached over ssh as that user, in
                  BatchMode) into tehas state unpack here. Then it compares
                  the store with the source's, runs bootstrap.sh user,
                  recreates the docs server and enables the units the source
                  had enabled. The source must be stopped and run the same
                  tag; the machine's tehas must be one industry manages,
                  which lists state-move among the rest. Timers and
                  paths stay stopped: run factory create next. --rehearse
                  passes --rehearse to pack and unpack, reports the store and
                  does nothing after, and leaves an inconsistent copy: destroy
                  and create the machine again, never start it on that copy.
                  A malformed --from exits 78 before anything runs
  factory drain   start nothing more and wait until no cycle runs, saying
                  every 5 minutes which cycles still run. After 30 minutes
                  it stops waiting and fails, naming them. The drain holds
                  until undrain, also then or if this command is stopped.
                  The factory keeps a hold note from the moment it holds the
                  drain: since when, who asked, and --reason, at most 200
                  characters on one line. industry status and the
                  millwright's sweep show it as held. While a create or an
                  upgrade of the same factory runs, it changes nothing and
                  exits 75
  factory grow    every factory whose size is larger than its running
                  machine: give the machine the new CPUs and memory while it
                  runs, reload systemd so tehas.slice takes 75% of it, and
                  check the slice. A smaller size is said and left to a drain
                  and factory create. The cycles tehas runs at once follow
                  at the next factory create, which is said too. The
                  settings pull runs it after every pull
  factory undrain clear the drain and its hold note; the loop sets the
                  factory's limits again. While a create or an upgrade of
                  the same factory runs, it changes nothing and exits 75
  factory start   start the factory's machine; a drain and its note still
                  hold, no longer marked stopped
  factory stop    stop the machine of a drained factory with no cycle
                  running; its hold note, made if there was none, is marked
                  stopped, and --reason replaces the drain's reason
  factory destroy delete a stopped machine, and with it its disk
  factory archive copy a factory's cycle history into [archive] dir and keep
                  its cursor, so each cycle is copied once: tehas export
                  --json --after <cursor> into a directory mktemp makes under
                  /var/tmp on the machine, then incus file pull of its cycles
                  into <dir>/history/<project>/, and the cursor written after
                  the copy lands. One run holds <dir>/history/<project>/
                  archive.lock; a second run of the same project exits 75.
                  With no cursor file the first run starts at the factory's
                  first cycle, and an archive that lacks that one gets it.
                  An archive of another store, as after a factory was made
                  again under its name, is moved beside it to
                  <project>.until-<cursor>, and the new one starts anew;
                  an export that finds nothing leaves the cursor as it
                  was. A failed export or copy exits 1 and leaves the cursor
                  too. Without [archive] it exits 78 before it touches the
                  machine. Then, when the factory's tehas api names
                  analytics, tehas analytics copy into the same
                  directory, copied to
                  <dir>/analytics/copies/<project>-<time>.db (exit
                  78 from tehas that says analytics is off is not a
                  failure; any other 78 is). Industry sends the copies
                  nowhere: a program that wants the numbers reads them
                  there. After a good fetch the run deletes each copy that
                  is older than 14 days and not the last of its month, but
                  none in a run that moved copies of 2.3 there. The newest
                  of each project stays. The run needs no secret
  factory add     make factories/<project>/ from a tehas instance directory
  factory set     change a factory's factory.toml. --app-id N --app-slug S,
                  with add or set, gives it an adapter's app of its own
                  ([adapter]; its key is INDUSTRY_FACTORY_APP_KEY in its own
                  secrets layer); --no-app takes it out
  millwright        one run of millwright: bring its tickets index up to date,
                  read each of its factories' parked issues, ask the model
                  through the gateway and act as its account. A
                  start is the factory's tehas start, as its user, on a
                  person's approval; a factory whose tehas api lacks
                  host-start or does not read is skipped
  millwright-gate the forced command of workshop's SSH key: runs
                  SSH_ORIGINAL_COMMAND when it is exactly status --json,
                  live --json, usage --json <project>, or factory drain,
                  undrain, hold, api, status, disk [--full], clean
                  [--dry-run], history --issue <n>, order, order
                  clear, order --issues <list> --only, plugin-skills
                  --chat <obeya|wizard|assistant>, plugin-approve <name>
                  <commit>, answer <n> <choice>
                  --by <login>, answer <n> --text - --by <login> or
                  question <n>, each of a
                  <project> that is a factory of [workshop], with
                  --state for status --json, and for usage and live unless
                  [gateway] records is set: the gateway's state directory is
                  beside it.
                  <choice> is retry, retry-text, park, update, end or
                  option:<k>, with <k> from 1 to 20 and no leading zero.
                  A drain through the gate keeps a hold note by the chat, and
                  an undrain clears it. factory hold prints held and the
                  note, or not held; a note that does not read exits 1.
                  A request that names a factory whose own files have a
                  problem exits 78 with them; the others are answered.
                  Anything else exits 77, and settings without [workshop] exit 78,
                  as does usage --json <project> when it cannot read the totals
  disk guard      read the disk that holds the Incus storage pool ([disk]
                  pool, by incus storage get <pool> source and df of it),
                  each factory's share of it, and what each running cycle
                  writes: tehas disk --cycles --json as the factory's user
                  when its tehas api lists cycle-writes; without it, who
                  writes there is unknown, and what ended since the last
                  turn: tehas history --json --after <cursor> when its
                  tehas api lists history. Then
                  say which of the two steps (prune, hold) each line of
                  [disk] calls for, with the last finding's for the undo
                  lines, and write the finding to
                  disk.json in --state. When the prune step is on, and at
                  most once an hour, run each factory's own cleaner,
                  tehasbot clean, as its user, when its tehas api lists
                  clean, each run bounded at 1500 s inside its machine.
                  A factory that stopped a cycle for its disk (the cap
                  disk in its history) runs its cleaner on the same turn,
                  whatever the prune step says; one that fails is tried
                  again an hour later. The hold is the
                  finding's hold step: while it is on or unknown the loop
                  gives every factory a limit of 0, and running cycles go
                  on. On a low disk the factory's own cycle stop acts;
                  the guard freezes nothing. No cycle is stopped and no
                  limit set here. --once is the only mode.
                  Malformed settings exit 78 before anything is read;
                  anything that could not be read, or a clean that
                  failed, is said and exits 1; an unread step is unknown,
                  not off, and takes no action. A factory with no machine
                  yet is said, asked nothing, and is no failure
  workshop create  make the workshop's container, `workshop`, or bring it
                  up to date: the container, pi and pi-rukas at the pinned
                  versions, the skills from --skills (by default
                  /usr/local/share/industry/skills), industry-workshop,
                  industry-mcp and industry-millwright from
                  /usr/local/bin, all as the release installs them, the
                  secrets as files of mode 600,
                  a clone of the settings, the gate's key as the
                  industry-gate user's one key with the gate forced, and
                  a sudoers rule that lets that user run the gate as
                  industry. Settings without [workshop], a secret it needs
                  missing, or no industry-gate user with a shell and no
                  other group (run init) exit 78 before anything runs, a
                  missing program or skill exits 1. Safe to run again.
                  --new-gate-key makes the gate's key anew and ends the
                  old one on the host first
  annex apply     make an annex's container, or bring it up to date: the
                  annex NAME names, or with none every annex industry
                  knows, in its code or by an [annex.NAME] entry with its
                  repo. A name it does not know, or an annex
                  it cannot run yet, exits 78 before anything runs. For
                  obeya: tehas-obeya from the release
                  [annex.obeya.release] pins, downloaded once into
                  industry's home and checked against the public key it
                  names on every run, its config.json,
                  INDUSTRY_GATEWAY_KEY_MILLWRIGHT as a file of mode 640,
                  INDUSTRY_ANNEX_OBEYA_KEY in a file only root reads for
                  its unit's environment, and its unit; then Caddy's names.
                  The Obeya item reaches each dashboard whose [workshop]
                  annexes hold obeya through the host bridge, so no factory
                  is touched; a factory the running workshop does not serve
                  Obeya for yet is named and makes the exit 1. With it off
                  everywhere the container is turned off. Settings, secrets
                  or a release key missing or malformed exit 78 before any
                  machine is touched or anything downloaded. An Obeya
                  release that carries no declaration, or whose declaration
                  does not fit the APIs this industry serves, exits 78
                  before any machine is touched, naming each API and both
                  versions; a release that is not signed with that key
                  exits 1. Safe to run again
  usage reconcile a person's account of a gap in the gateway's records:
                  records it lost when it could not write them, or held
                  when it stopped, from the time its failure began (--from,
                  as the loop names it, RFC 3339) to when it wrote again.
                  A gap that reaches into this month holds every budget,
                  the day budgets too, until it is reconciled. Appends to
                  gaps.jsonl beside the records the tokens the lost
                  requests cost (--tokens, a count of 0 or more), who ran
                  it (INDUSTRY_BY, then SUDO_USER, then USER) and when,
                  with the file locked from its read to its append. They
                  count against every factory's and pool's budget on the
                  day the gap began, or the month's first day for a gap
                  that began before the month, as a lost record names no
                  one. Of two gaps that begin in the same second, the
                  oldest still waiting is reconciled. --state is the
                  loop's, and the records are found as the loop finds them.
                  A --from that begins no gap in gaps.jsonl but one the
                  loop holds in its state (loop.json), as a gap the
                  gateway could not write, writes that gap, closed and
                  stopped, with its reconcile.
                  Nothing is written unless it exits 0. It exits
                  78 for malformed settings, or settings that name no
                  records file the loop reads;
                  64 for a --from that is not a time, --tokens that is
                  not a count, or a --from that begins no closed gap
                  waiting to be reconciled and none the loop holds;
                  75 for a gap still open, or for a gap the loop holds
                  while live.json says the gateway's records fail or is
                  stale: try again once it closes, or once the gateway
                  writes its records again;
                  1 for a gaps file that cannot be read or written, or is
                  missing where the loop holds the gap, or whose lock
                  (gaps.jsonl.lock, made by the gateway alone) another held
                  for over 2 s
  pool set        change a pool in industry.toml, or add one
                  These three change files in --repo only, keeping their
                  comments. A change that leaves the settings malformed is
                  put back. Review it and open a pull request
  plugin list     the plugins industry.toml lists: the version, the start of
                  the commit, and the factories each is on for
  plugin disable  take a plugin off the factories named, or off all, in
                  industry.toml in --repo, as the three above do. Its entry
                  stays, with the commit and the grants a person said yes to.
                  It says what takes the plugin off a factory that runs it,
                  and which of those named had it off already
  --tokens-per-day N / --tokens-per-month N
                  the token budget of a factory (factory add or set) or a pool
                  (pool set): what it may spend of industry's models in a
                  UTC day or in a calendar month, one of the two. At it the
                  loop starts no new cycle; what runs keeps running
  --no-budget     the budget is gone: the loop holds the factory by priority
                  alone, as it does when no budget is set
  --repo          the settings directory: industry.toml and factories/
  --state         a directory of the loop's own: its lock and its held clocks.
                  For millwright, a directory for its own lock
  --records       the gateway's records file, `[gateway] records` in
                  industry.toml: with it, status adds the token totals for
                  today and this hour. As given: status does not read the
                  settings for the path. A file it cannot read exits 78,
                  the way malformed settings do; a snapshot it cannot read
                  exits 1
  --secrets       industry's tokens, outside the settings directory, each file mode
                  600: industry.env for every factory, and <project>.env for
                  one, whose names win. Together they become the factory's
                  ~/.config/tehas/env
  --once          one turn, then exit
  --json          the view of the snapshot, version 1 under \"api\"
                  (api/status.schema.json), with the same totals under
                  \"usage\"";

// The statuses this command ends with, named. docs/contract.md's "Exit
// statuses" holds the meanings; these are the numbers sysexits and tehas
// have for the cases. They live in the file that ends with them: the
// surface generator reads the consts of a file only when its text names
// `ExitCode::`, and api/surface-2.1.txt lists what it finds.
/// It failed: something could not be read, run or written.
pub const EX_FAILED: u8 = 1;
/// `queue check` alone: the queue was not read ([`queue::code`]).
pub const EX_NOT_READ: u8 = 2;
/// The command line is not one the usage text names, as in tehas.
pub const EX_USAGE: u8 = 64;
/// Busy: another run holds the lock. Try again later.
pub const EX_BUSY: u8 = 75;
/// The settings or the secrets are missing or malformed, checked before
/// anything is touched, as tehas ends with 78 for these too.
pub const EX_CONFIG: u8 = 78;

enum Edit {
    Add {
        name: String,
        instance: PathBuf,
    },
    Set {
        name: String,
    },
    Pool {
        name: String,
        ceiling: Option<u32>,
        max_wait: Option<i64>,
        budget: Option<Option<settings::Budget>>,
    },
    /// Off for `factories`, or for every one with None.
    PluginOff {
        name: String,
        factories: Option<Vec<String>>,
    },
}

enum Args {
    QueueCheck {
        factory: String,
        repo: PathBuf,
        json: bool,
    },
    Edit {
        edit: Edit,
        repo: PathBuf,
        change: settings::FactoryChange,
    },
    PluginList {
        repo: PathBuf,
    },
    PluginChange {
        repo: PathBuf,
        order: provision::PluginOrder,
    },
    Loop {
        repo: PathBuf,
        state: PathBuf,
        /// Industry's secrets. The reader of the factories' pull requests
        /// awaiting review is made only when these are present. None: a
        /// factory with a `wip` starts nothing new.
        secrets: Option<PathBuf>,
        once: bool,
    },
    Status {
        state: PathBuf,
        records: Option<PathBuf>,
        /// The settings the view lists are read against; none named: the
        /// host's own.
        repo: Option<PathBuf>,
        json: bool,
        line: bool,
    },
    Millwright {
        repo: PathBuf,
        state: PathBuf,
        secrets: PathBuf,
    },
    OmIntake {
        repo: PathBuf,
        state: PathBuf,
        secrets: PathBuf,
    },
    Gate {
        repo: PathBuf,
        state: Option<PathBuf>,
    },
    Disk {
        repo: PathBuf,
        state: PathBuf,
    },
    Grow {
        repo: PathBuf,
    },
    Workshop {
        repo: PathBuf,
        secrets: PathBuf,
        skills: PathBuf,
        new_gate_key: bool,
    },
    AnnexApply {
        /// None for every annex of the registry.
        name: Option<String>,
        repo: PathBuf,
        secrets: PathBuf,
    },
    UsageReconcile {
        from: DateTime<Utc>,
        tokens: u64,
        repo: PathBuf,
        state: PathBuf,
    },
    Factory {
        op: Op,
        name: String,
        repo: PathBuf,
        secrets: Option<PathBuf>,
        delete_disk: bool,
        from: Option<String>,
        rehearse: bool,
        no_drain: bool,
        tag: Option<String>,
        reason: Option<String>,
        project: Option<String>,
    },
}

fn args() -> Option<Args> {
    let mut it = std::env::args().skip(1);
    let command = it.next()?;
    let factory = match command.as_str() {
        "loop" => None,
        "status" => {
            let (mut state, mut records, mut repo, mut json, mut line) =
                (None, None, None, false, false);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--state" => state = Some(PathBuf::from(it.next()?)),
                    "--records" => records = Some(PathBuf::from(it.next()?)),
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--json" => json = true,
                    "--line" => line = true,
                    _ => return None,
                }
            }
            // The table is the line's records alone: no JSON, no totals.
            if line && (json || records.is_some()) {
                return None;
            }
            return Some(Args::Status {
                state: state?,
                records,
                repo,
                json,
                line,
            });
        }
        "queue" => {
            if it.next()? != "check" {
                return None;
            }
            let factory = it.next().filter(|f| settings::is_name(f))?;
            let (mut repo, mut json) = (None, false);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--json" => json = true,
                    _ => return None,
                }
            }
            return Some(Args::QueueCheck {
                factory,
                repo: repo?,
                json,
            });
        }
        "millwright" => {
            let (mut repo, mut state, mut secrets) = (None, None, None);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--state" => state = Some(PathBuf::from(it.next()?)),
                    "--secrets" => secrets = Some(PathBuf::from(it.next()?)),
                    _ => return None,
                }
            }
            return Some(Args::Millwright {
                repo: repo?,
                state: state?,
                secrets: credentials(secrets)?,
            });
        }
        "om" if it.next().as_deref() == Some("intake") => {
            let (mut repo, mut state, mut secrets) = (None, None, None);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--state" => state = Some(PathBuf::from(it.next()?)),
                    "--secrets" => secrets = Some(PathBuf::from(it.next()?)),
                    _ => return None,
                }
            }
            return Some(Args::OmIntake {
                repo: repo?,
                state: state?,
                secrets: credentials(secrets)?,
            });
        }
        "millwright-gate" => {
            let (mut repo, mut state) = (None, None);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--state" => state = Some(PathBuf::from(it.next()?)),
                    _ => return None,
                }
            }
            return Some(Args::Gate { repo: repo?, state });
        }
        "disk" if it.next().as_deref() == Some("guard") => {
            let (mut repo, mut state, mut once) = (None, None, false);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--state" => state = Some(PathBuf::from(it.next()?)),
                    "--once" => once = true,
                    _ => return None,
                }
            }
            // Part 1 has only the one turn; a guard that loops comes later.
            if !once {
                return None;
            }
            return Some(Args::Disk {
                repo: repo?,
                state: state?,
            });
        }
        "workshop" if it.next().as_deref() == Some("create") => {
            let (mut repo, mut secrets, mut skills) = (None, None, None);
            let mut new_gate_key = false;
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--new-gate-key" => new_gate_key = true,
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--secrets" => secrets = Some(PathBuf::from(it.next()?)),
                    "--skills" => skills = Some(PathBuf::from(it.next()?)),
                    _ => return None,
                }
            }
            return Some(Args::Workshop {
                repo: repo?,
                secrets: credentials(secrets)?,
                skills: skills.unwrap_or_else(|| provision::layout::Layout::system().skills()),
                new_gate_key,
            });
        }
        "annex" if it.next().as_deref() == Some("apply") => {
            let (mut name, mut repo, mut secrets) = (None, None, None);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--secrets" => secrets = Some(PathBuf::from(it.next()?)),
                    _ if name.is_none() && !a.starts_with('-') => name = Some(a),
                    _ => return None,
                }
            }
            let (repo, secrets) = (repo?, credentials(secrets)?);
            return Some(Args::AnnexApply {
                name,
                repo,
                secrets,
            });
        }
        "usage" if it.next().as_deref() == Some("reconcile") => {
            let (mut from, mut tokens, mut repo, mut state) = (None, None, None, None);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--from" => {
                        let at = DateTime::parse_from_rfc3339(&it.next()?).ok()?;
                        from = Some(at.with_timezone(&Utc));
                    }
                    "--tokens" => tokens = Some(it.next()?.parse::<u64>().ok()?),
                    "--repo" => repo = Some(PathBuf::from(it.next()?)),
                    "--state" => state = Some(PathBuf::from(it.next()?)),
                    _ => return None,
                }
            }
            return Some(Args::UsageReconcile {
                from: from?,
                tokens: tokens?,
                repo: repo?,
                state: state?,
            });
        }
        "pool" if it.next().as_deref() == Some("set") => return edit_args(None, it.next()?, it),
        "plugin" => return plugin_args(it),
        "factory" => {
            let sub = it.next()?;
            if sub == "add" || sub == "set" {
                return edit_args(Some(sub), it.next()?, it);
            }
            if sub == "grow" {
                let mut repo = None;
                while let Some(a) = it.next() {
                    match a.as_str() {
                        "--repo" => repo = Some(PathBuf::from(it.next()?)),
                        _ => return None,
                    }
                }
                return Some(Args::Grow { repo: repo? });
            }
            let op = Op::parse(&sub)?;
            Some((op, it.next()?))
        }
        _ => return None,
    };
    let op = factory.as_ref().map(|(op, _)| *op);
    let (mut repo, mut state, mut secrets, mut once, mut delete_disk) =
        (None, None, None, false, false);
    let (mut from, mut rehearse, mut no_drain, mut tag) = (None, false, false, None);
    let mut project = None;
    let mut reason = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" => repo = Some(PathBuf::from(it.next()?)),
            "--state" if op.is_none() => state = Some(PathBuf::from(it.next()?)),
            "--once" if op.is_none() => once = true,
            "--secrets" if matches!(op, None | Some(Op::Create | Op::Upgrade | Op::Archive)) => {
                secrets = Some(PathBuf::from(it.next()?))
            }
            "--from" if op == Some(Op::Adopt) => from = Some(it.next()?),
            "--rehearse" if op == Some(Op::Adopt) => rehearse = true,
            "--no-drain" if op == Some(Op::Upgrade) => no_drain = true,
            "--tag" if op == Some(Op::Upgrade) => tag = Some(it.next()?),
            "--delete-disk" if op == Some(Op::Destroy) => delete_disk = true,
            "--project" if op == Some(Op::Create) => project = Some(it.next()?),
            "--reason" if matches!(op, Some(Op::Drain | Op::Stop)) => reason = Some(it.next()?),
            _ => return None,
        }
    }
    Some(match factory {
        None => Args::Loop {
            repo: repo?,
            state: state?,
            secrets: credentials(secrets),
            once,
        },
        Some((op, name)) => {
            let secrets = credentials(secrets);
            if matches!(op, Op::Create | Op::Upgrade) && secrets.is_none() {
                return None;
            }
            if op == Op::Adopt && from.is_none() {
                return None;
            }
            Args::Factory {
                op,
                name,
                repo: repo?,
                secrets,
                delete_disk,
                from,
                rehearse,
                no_drain,
                tag,
                reason,
                project,
            }
        }
    })
}

/// The `--secrets` given, or the credentials a unit was started with.
fn credentials(flag: Option<PathBuf>) -> Option<PathBuf> {
    industry::secrets_dir(flag, |v| std::env::var(v).ok())
}

/// The arguments of `plugin list`, `disable`, `enable` and `update`.
fn plugin_args(mut it: impl Iterator<Item = String>) -> Option<Args> {
    let list = match it.next()?.as_str() {
        "list" => true,
        "disable" => false,
        "enable" => return plugin_change_args(true, it),
        "update" => return plugin_change_args(false, it),
        _ => return None,
    };
    let (mut repo, mut name, mut all, mut factories) = (None, None, false, Vec::new());
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" => repo = Some(PathBuf::from(it.next()?)),
            "--factory" if !list => factories.push(it.next()?),
            "--all" if !list => all = true,
            _ if !list && name.is_none() && !a.starts_with('-') => name = Some(a),
            _ => return None,
        }
    }
    let repo = repo?;
    if list {
        return Some(Args::PluginList { repo });
    }
    // One of the two, so that where it goes off is always said.
    if all != factories.is_empty() {
        return None;
    }
    Some(Args::Edit {
        edit: Edit::PluginOff {
            name: name?,
            factories: (!all).then_some(factories),
        },
        repo,
        change: settings::FactoryChange::default(),
    })
}

/// The arguments of `plugin enable` and, without `enable`, `plugin update`.
/// Each value is given once, but for `--factory`.
fn plugin_change_args(enable: bool, mut it: impl Iterator<Item = String>) -> Option<Args> {
    use provision::{PluginOrder as Order, PluginWhat as What};
    let (mut repo, mut name, mut from, mut version, mut yes) = (None, None, None, None, None);
    let (mut all, mut factories, mut clone) = (false, Vec::new(), None);
    while let Some(a) = it.next() {
        let once = match a.as_str() {
            "--repo" => &mut repo,
            "--version" => &mut version,
            "--yes" => &mut yes,
            "--clone" => &mut clone,
            "--from" if enable => &mut from,
            "--factory" if enable => {
                factories.push(it.next()?);
                continue;
            }
            "--all" if enable => {
                all = true;
                continue;
            }
            _ if name.is_none() && !a.starts_with('-') => {
                name = Some(a);
                continue;
            }
            _ => return None,
        };
        if once.replace(it.next()?).is_some() {
            return None;
        }
    }
    if yes.as_deref().is_some_and(|c| !settings::is_commit(c)) {
        return None;
    }
    let what = if enable {
        // One of the two, so that where it goes on is always said.
        if all != factories.is_empty() {
            return None;
        }
        What::Enable {
            from,
            version,
            factories: (!all).then_some(factories),
        }
    } else {
        What::Update { version: version? }
    };
    Some(Args::PluginChange {
        repo: PathBuf::from(repo?),
        order: Order {
            name: name?,
            what,
            clone: clone.map(PathBuf::from),
            yes,
        },
    })
}

/// The arguments of `factory add`, `factory set` (`sub`) and `pool set`.
fn edit_args(
    sub: Option<String>,
    name: String,
    mut it: impl Iterator<Item = String>,
) -> Option<Args> {
    let mut change = settings::FactoryChange::default();
    let (mut repo, mut instance, mut ceiling, mut max_wait) = (None, None, None, None);
    // A budget, as the flags gave it: `Some(..)` means the person asked for
    // one to be set or cleared. `none` says it was cleared.
    let (mut day, mut month, mut none) = (None, None, false);
    let factory = sub.is_some();
    // A factory's own app: its ID and slug together, or --no-app alone.
    let (mut app_id, mut app_slug, mut no_app) = (None, None, false);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" => repo = Some(PathBuf::from(it.next()?)),
            "--instance" if sub.as_deref() == Some("add") => {
                instance = Some(PathBuf::from(it.next()?))
            }
            "--tag" if factory => change.tag = Some(it.next()?),
            "--pool" if factory => change.pool = Some(it.next()?),
            "--size" if factory => change.size = Some(it.next()?),
            "--priority" if factory => change.priority = Some(it.next()?),
            "--ceiling" if !factory => ceiling = Some(it.next()?.parse().ok()?),
            "--max-wait" if !factory => max_wait = Some(it.next()?.parse().ok()?),
            "--tokens-per-day" => day = Some(it.next()?.parse().ok()?),
            "--tokens-per-month" => month = Some(it.next()?.parse().ok()?),
            "--no-budget" => none = true,
            "--app-id" if factory && app_id.is_none() => app_id = Some(it.next()?.parse().ok()?),
            "--app-slug" if factory && app_slug.is_none() => app_slug = Some(it.next()?),
            "--no-app" if factory => no_app = true,
            _ => return None,
        }
    }
    // One span, or none: settings refuses a budget with both, and the
    // command says so with the same words rather than a parse failure.
    let budget = if none {
        if day.is_some() || month.is_some() {
            return None;
        }
        Some(None)
    } else {
        match (day, month) {
            (None, None) => None,
            (Some(n), None) => Some(Some(settings::Budget {
                tokens_per_day: Some(n),
                tokens_per_month: None,
            })),
            (None, Some(n)) => Some(Some(settings::Budget {
                tokens_per_day: None,
                tokens_per_month: Some(n),
            })),
            (Some(_), Some(_)) => return None,
        }
    };
    let app = match (app_id, app_slug, no_app) {
        (None, None, false) => None,
        (None, None, true) => Some(None),
        (Some(app_id), Some(slug), false) => Some(Some(settings::FactoryAdapter { app_id, slug })),
        _ => return None,
    };
    let change = settings::FactoryChange {
        budget,
        app,
        ..change
    };
    let edit = match sub.as_deref() {
        Some("add") => Edit::Add {
            name,
            instance: instance?,
        },
        Some(_) => Edit::Set { name },
        None => Edit::Pool {
            name,
            ceiling,
            max_wait,
            budget,
        },
    };
    Some(Args::Edit {
        edit,
        repo: repo?,
        change,
    })
}

fn log(line: &str) {
    #[cfg(test)]
    tests::said(line);
    warn("industry", line);
}

/// `line` on stderr after `prefix`, as one entry.
fn warn(prefix: &str, line: &str) {
    let text = format!("{prefix}: {}\n", provision::entry(line));
    provision::tell(std::io::stderr(), &text);
}

/// The answer `text` on stdout, as a terminal may show it: a factory's words
/// are in it. One that cannot be written fails the command.
fn show(text: &str) {
    println!("{}", provision::plain(text));
}

/// `line` on stderr after `prefix`, and with the UTC time in the host's
/// journal under `tag`. A journal that cannot be written says so on stderr
/// and changes nothing else: what was done is done.
fn journal(tag: &str, prefix: &str, line: &str) {
    warn(prefix, line);
    let at = provision::line(Utc::now(), line);
    if let Err(e) = provision::journal_write(&provision::create::System, tag, &at) {
        warn(prefix, &e.to_string());
    }
}

/// The host the commands act on: the machine itself. A test of this
/// program puts it in a folder of the test's ([`tests`]), whose owner the
/// settings are then loaded as, as root loads them.
fn host() -> provision::layout::Layout {
    #[cfg(test)]
    if let Some(l) = tests::host() {
        return l;
    }
    provision::layout::Layout::system()
}

#[tokio::main]
async fn main() -> ExitCode {
    let all: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = industry::host::cli::main(&all) {
        return code;
    }
    let Some(args) = args() else {
        eprintln!("{}\n{}", queue::fill!(USAGE), industry::host::cli::USAGE);
        return ExitCode::from(EX_USAGE);
    };
    match args {
        Args::Loop {
            repo,
            state,
            secrets,
            once,
        } => run_loop(&repo, &state, secrets.as_deref(), once).await,
        Args::QueueCheck {
            factory,
            repo,
            json,
        } => queue_check(&factory, &repo, json).await,
        Args::Status {
            state, line: true, ..
        } => status_line(&state),
        Args::Status {
            state,
            records,
            repo,
            json,
            line: false,
        } => status(&state, records.as_deref(), repo.as_deref(), json),
        Args::Millwright {
            repo,
            state,
            secrets,
        } => millwright(&repo, &state, &secrets).await,
        Args::OmIntake {
            repo,
            state,
            secrets,
        } => om_intake(&repo, &state, &secrets).await,
        Args::Gate { repo, state } => gate(&repo, state.as_deref()).await,
        Args::Disk { repo, state } => disk_guard(&repo, &state),
        Args::Grow { repo } => grow(&repo),
        Args::Workshop {
            repo,
            secrets,
            skills,
            new_gate_key,
        } => {
            let turn = match std::env::var_os(service_containers::workshop::WAITS) {
                Some(_) => Turn::Waits,
                None => Turn::Now,
            };
            let runner = provision::create::System;
            workshop_create(&runner, &repo, &secrets, &skills, turn, new_gate_key)
        }
        Args::AnnexApply {
            name,
            repo,
            secrets,
        } => {
            let names: Vec<&str> = name.iter().map(String::as_str).collect();
            annex_apply(&provision::create::System, &names, &repo, &secrets)
        }
        Args::UsageReconcile {
            from,
            tokens,
            repo,
            state,
        } => usage_reconcile(from, tokens, &repo, &state),
        Args::Edit { edit, repo, change } => edit_settings(&edit, &repo, &change),
        Args::PluginList { repo } => plugin_list(&repo),
        Args::PluginChange { repo, order } => plugin_change(&repo, &order),
        Args::Factory {
            op,
            name,
            repo,
            secrets,
            delete_disk,
            from,
            rehearse,
            no_drain,
            tag,
            reason,
            project,
        } => {
            let adopt = from.as_deref().map(|f| (f, rehearse));
            factory(
                op,
                &name,
                &repo,
                secrets.as_deref(),
                adopt,
                Flags {
                    delete_disk,
                    no_drain,
                    tag: tag.as_deref(),
                    reason: reason.as_deref(),
                    project: project.as_deref(),
                },
            )
            .await
        }
    }
}

/// `industry usage reconcile`: 78 for the settings, 64 for a gap that is
/// not one to reconcile, 75 for a gap still open, 1 for the gaps file
/// failing.
fn usage_reconcile(from: DateTime<Utc>, tokens: u64, repo: &Path, state: &Path) -> ExitCode {
    let loaded = match first_settings(repo) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let s = &loaded.settings;
    let setting = s.gateway.as_ref().and_then(|g| g.records.as_deref());
    let records = match usage::records_path(setting, Some(state))
        .and_then(|r| industry_loop::check_records(&r, Some(state)).map(|()| r))
    {
        Ok(records) => records,
        Err(e) => {
            log(&format!("usage reconcile: {e}"));
            return ExitCode::from(EX_CONFIG);
        }
    };
    let by = asked_by();
    // The gaps the loop holds that the file may lack. A loop.json that does
    // not read stops the loop, which says so; here it gives none.
    let held = industry_loop::load(state)
        .map(|saved| saved.gaps)
        .unwrap_or_default();
    let now = Utc::now();
    // Why the gateway's records are not trusted now, by live.json as the
    // loop reads it: the loop's latch is not closed then.
    let untrusted = match gateway::live::path(&records).map(|live| {
        let text = std::fs::read_to_string(&live);
        (live, text)
    }) {
        Ok((_, Err(e))) if e.kind() == std::io::ErrorKind::NotFound => None,
        Ok((live, Err(e))) => Some(format!("{}: {e}", live.display())),
        Ok((live, Ok(text))) => {
            usage::records_trusted(Some(&text), &live, Some(&[]), &mut Vec::new(), now, now).err()
        }
        Err(e) => Some(e),
    };
    match gateway::records::reconcile(
        &records,
        from,
        tokens,
        &by,
        now,
        &held,
        untrusted.as_deref(),
    ) {
        Ok(gap) => {
            println!(
                "the gap from {} to {} ({} records lost) is reconciled: {tokens} tokens, by {by}",
                gap.from,
                gap.to.as_deref().unwrap_or("now"),
                gap.lost
            );
            ExitCode::SUCCESS
        }
        Err(gateway::records::Refusal::NoGap(why)) => {
            log(&format!("usage reconcile: {why}"));
            ExitCode::from(EX_USAGE)
        }
        Err(gateway::records::Refusal::Open(why)) => {
            log(&format!("usage reconcile: {why}"));
            ExitCode::from(EX_BUSY)
        }
        Err(gateway::records::Refusal::Failed(why)) => {
            log(&format!("usage reconcile: {why}"));
            ExitCode::from(EX_FAILED)
        }
    }
}

/// Who asked, as the host command passes it through systemd-run, or as sudo
/// or the login says.
fn asked_by() -> String {
    provision::who(
        ["INDUSTRY_BY", "SUDO_USER", "USER"]
            .iter()
            .find_map(|v| std::env::var(v).ok())
            .as_deref(),
    )
}

/// Settings, or exit 78 as tehas does for missing or malformed ones: checked
/// before anything touches a factory.
/// The settings are loaded as root loads them ([`provision::layout::load_settings`]):
/// run as root, from a copy of root's own, kept while they are.
fn first_settings(repo: &Path) -> Result<Loaded, ExitCode> {
    let loaded = settings_of(repo)?;
    loaded.settings.notes.iter().for_each(|n| log(n));
    Ok(loaded)
}

/// [`settings_of`] with the factory `name` in them, or exit 78.
fn settings_with(repo: &Path, name: &str) -> Result<Loaded, ExitCode> {
    let loaded = settings_of(repo)?;
    if !loaded.settings.factories.contains_key(name) {
        log(&format!(
            "no factory {name} in {}/factories",
            repo.display()
        ));
        return Err(ExitCode::from(EX_CONFIG));
    }
    Ok(loaded)
}

/// [`first_settings`] with their notes not said.
fn settings_of(repo: &Path) -> Result<Loaded, ExitCode> {
    provision::layout::load_settings(&host(), repo).map_err(|problems| {
        for p in &problems.0 {
            log(p);
        }
        ExitCode::from(EX_CONFIG)
    })
}

/// One turn of the disk guard: read, say, record, then take the safe
/// actions when the prune step or a stop for the disk calls for them, and
/// record again.
/// `industry factory grow`: each factory's machine grown to its size while
/// it runs, see [`provision::create::grow`]. One factory that cannot be
/// grown is said and the others go on; the run then fails.
fn grow(repo: &Path) -> ExitCode {
    let loaded = match first_settings(repo) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let s = &loaded.settings;
    let Backend::Incus {
        user,
        image,
        project,
        ..
    } = &s.backend;
    let runner = provision::create::OnProject::new(project.clone());
    let mut failed = false;
    for (name, f) in &s.factories {
        let m = provision::create::Machine {
            name,
            user,
            image,
            cpus: f.limits.cpus,
            memory_gib: f.limits.memory_gib,
        };
        let mut say = |line: &str| log(&format!("{name}: {line}"));
        if let Err(e) = provision::create::grow(&runner, &m, f.limits.concurrency, &mut say) {
            log(&format!("{name}: grow stopped: {e}"));
            failed = true;
        }
    }
    if failed {
        ExitCode::from(EX_FAILED)
    } else {
        ExitCode::SUCCESS
    }
}

fn disk_guard(repo: &Path, state: &Path) -> ExitCode {
    let loaded = match first_settings(repo) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let s = &loaded.settings;
    let say = |line: &str| println!("industry disk: {}", provision::entry(line));
    // A last finding that does not read is said in the finding, and its
    // steps count as unknown rather than off.
    let last = provision::disk::load(state);
    let at = Utc::now().timestamp();
    // The guard reads the pool's figures through the machine port: the run
    // asks the same project the settings name, as the steps inside disk.rs do.
    let Backend::Incus { project, .. } = &s.backend;
    let runner = provision::create::OnProject::new(project.clone());
    let mut finding = provision::disk::read_after(
        &runner,
        s,
        at,
        last.as_ref().map(Option::as_ref).map_err(String::as_str),
    );
    finding.lines.iter().for_each(|l| say(l));
    let save = |finding: &provision::disk::Finding| {
        provision::disk::save(state, finding).map_err(|e| {
            say(&format!(
                "the finding could not be written to {}: {e}",
                state.join(provision::disk::FINDING).display()
            ));
            ExitCode::from(EX_FAILED)
        })
    };
    // The reading is written before the actions, which can take minutes.
    if let Err(code) = save(&finding) {
        return code;
    }
    let before = finding.lines.clone();
    let acted = provision::disk::act(&runner, s, &mut finding);
    finding
        .lines
        .iter()
        .filter(|l| !before.contains(l))
        .for_each(|l| say(l));
    if let Err(code) = save(&finding) {
        return code;
    }
    if finding.unread.is_empty() && acted {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(EX_FAILED)
    }
}

/// The flags of a factory command besides its name: only the ones that
/// belong to `op` carry a value.
struct Flags<'a> {
    delete_disk: bool,
    no_drain: bool,
    tag: Option<&'a str>,
    reason: Option<&'a str>,
    /// `--project <name>` on `factory create`: the Incus project of the
    /// run, over `[backend] project`. The only factory command that takes
    /// it: it is the one that reads and makes machines from a person's
    /// command line.
    project: Option<&'a str>,
}

/// Why a command did not get the lock of its factory, and its exit. `drains`
/// for a drain or an undrain.
fn locked_out(e: settings::Locked, drains: bool) -> (String, u8) {
    let held = match e {
        settings::Locked::Failed(e) => return (e, EX_FAILED),
        settings::Locked::Held(held) => held,
    };
    let at_work = lifecycle::at_work(&held);
    let why = if lifecycle::by_a_drain(&held) {
        format!("{at_work}: this one changed nothing. Run it again")
    } else if drains {
        format!(
            "{at_work}, and nothing else changes the factory's drain beside it: this one changed \
             nothing. Run it again once that has ended"
        )
    } else {
        format!(
            "another {}: this one changed nothing",
            at_work.trim_start_matches("a ")
        )
    };
    (why, EX_BUSY)
}

async fn factory(
    op: Op,
    name: &str,
    repo: &Path,
    secrets: Option<&Path>,
    adopt: Option<(&str, bool)>,
    flags: Flags<'_>,
) -> ExitCode {
    let Flags {
        delete_disk,
        no_drain,
        tag,
        reason,
        project: want,
    } = flags;
    // A `--project` that is not a name stops the command before it loads
    // the settings or asks the host anything.
    if let Err(e) = industry::check_project(want) {
        log(&e);
        return ExitCode::from(EX_USAGE);
    }
    // Checked before anything touches a machine.
    if let Some(r) = reason
        && let Err(e) = provision::check_reason(r)
    {
        log(&e);
        return ExitCode::from(EX_USAGE);
    }
    // Before the settings, the tokens and the lock can refuse the command:
    // what an earlier run left goes even where this one goes no further.
    if matches!(op, Op::Create | Op::Upgrade) {
        provision::create::clear_scratch(&mut |line| log(&format!("{name}: {line}")));
    }
    // Asked before the lock, so that nothing refused here makes its file.
    let locks = matches!(op, Op::Create | Op::Upgrade | Op::Drain | Op::Undrain);
    if locks && let Err(code) = settings_with(repo, name) {
        return code;
    }
    // A tokens line the grammar does not take, or a token industry refuses,
    // is a setting: 78, before anything touches a machine.
    if matches!(op, Op::Create | Op::Upgrade)
        && let Some(secrets) = secrets
    {
        let refused = provision::create::refused_tokens(secrets, repo, name);
        if !refused.is_empty() {
            refused.iter().for_each(|e| log(&format!("{name}: {e}")));
            return ExitCode::from(EX_CONFIG);
        }
    }
    let lock = match op {
        Op::Create | Op::Upgrade => lifecycle::change_lock(&host(), name),
        Op::Drain | Op::Undrain => lifecycle::drain_lock(&host(), name),
        _ => Ok(None),
    };
    // A create and an upgrade hold it to the end of the work, a drain and an
    // undrain until the drain stands or is gone.
    let mut lock = match lock {
        Ok(lock) => lock,
        Err(e) => {
            let (why, code) = locked_out(e, matches!(op, Op::Drain | Op::Undrain));
            log(&format!("{name}: {why}"));
            return ExitCode::from(code);
        }
    };
    // The settings that count: another create or upgrade changes them no more.
    let loaded = match settings_with(repo, name) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let s = &loaded.settings;
    s.notes.iter().for_each(|n| log(n));
    if let Some((from, _)) = adopt
        && !provision::valid_source(from)
    {
        log(&format!("--from {from:?} is not user@host"));
        return ExitCode::from(EX_CONFIG);
    }
    let Backend::Incus {
        user,
        image,
        source,
        ..
    } = &s.backend;
    // The project of this run: the flag over the settings, as the host's
    // doctor and upgrade resolve it. Every machine line of the runner and
    // of the factory backend carries it, so a host whose client selected
    // another project still reads and makes industry's machines.
    let project = industry::host::cli::want_project(want, Some(s));
    let backend = Incus {
        user: user.clone(),
        project: project.clone(),
    };
    let runner = provision::create::OnProject::new(project);
    if matches!(op, Op::Create | Op::Upgrade) {
        for kind in [SignalKind::interrupt(), SignalKind::terminate()] {
            if let Ok(mut asked) = signal(kind) {
                let interrupted = runner.interrupted.clone();
                tokio::spawn(async move {
                    asked.recv().await;
                    let _ = interrupted.set(std::time::Instant::now());
                });
            }
        }
    }
    // The note a drain or stop keeps: who asked.
    let hold = provision::Hold {
        since: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        by: asked_by(),
        reason: reason.map(str::to_owned),
        stopped: false,
    };
    // A create, drain, undrain or upgrade leaves its lines in the journal, as the
    // gate's do, so every drain industry starts has one. The first is
    // written before anything waits: a drain cut off while it waits for a
    // cycle is still on the host.
    let verb = match op {
        Op::Create => Some("create"),
        Op::Drain => Some("drain"),
        Op::Undrain => Some("undrain"),
        Op::Upgrade => Some("upgrade"),
        _ => None,
    };
    let note = |outcome: &str| {
        let Some(verb) = verb else { return };
        let line = provision::line(Utc::now(), &format!("factory {verb} {name}: {outcome}"));
        if let Err(e) = provision::journal_write(&runner, provision::FACTORY, &line) {
            log(&format!("{name}: {e}"));
        }
    };
    note("started");
    let mut said = String::new();
    let mut say = |line: &str| {
        log(&format!("{name}: {line}"));
        said = line.to_owned();
    };
    let done = match op {
        Op::Adopt => {
            let (from, rehearse) = adopt.unwrap_or_default();
            let Some(size) = s.factories.get(name).map(|f| &f.limits) else {
                log(&format!("{name}: no size in the settings"));
                return ExitCode::from(EX_CONFIG);
            };
            let m = provision::create::Machine {
                name,
                user,
                image,
                cpus: size.cpus,
                memory_gib: size.memory_gib,
            };
            let tree = match source {
                settings::Source::Release { .. } => m.current(),
                settings::Source::Checkout { .. } => m.platform(),
            };
            let ssh = s
                .factories
                .get(name)
                .is_some_and(|f| !f.machine.ssh_keys.is_empty());
            let moved = provision::adopt(&runner, &m, &tree, from, rehearse, &mut say);
            moved
                .map_err(lifecycle::Stop::Failed)
                .map(|()| {
                    if rehearse {
                        say(&format!(
                            "rehearsed; the machine now holds an inconsistent copy and must not be started on it. Rebuild it: sudo industry factory destroy {name} --delete-disk, then sudo industry factory create {name}"
                        ));
                    } else {
                        if !ssh {
                            say("no ssh_keys in [machine] of factory.toml: a login that reached the source does not reach this machine");
                        }
                        say(&format!(
                            "adopted; the timers and paths are stopped. The product's clone is as the source left it: create fast-forwards it through tehas setup from a tehas release; from a tehas checkout, if create stops at the gates, fast-forward it as the factory's user. Next: sudo industry factory create {name}"
                        ));
                    }
                })
        }
        Op::Create => {
            let secrets = secrets.unwrap_or(Path::new(""));
            // A setting to fix is refused before the machine is touched.
            lifecycle::create_factory(
                &runner,
                &backend,
                s,
                lifecycle::Create {
                    repo,
                    secrets,
                    name,
                    industry_version: industry::version(),
                },
                &mut say,
            )
            .await
            .map(|()| {
                say("installed; install.sh --check passed");
            })
        }
        Op::Upgrade => {
            let secrets = secrets.unwrap_or(Path::new(""));
            // The check of the settings checkout asks who runs this: the
            // elevated run of a host upgrade is the industry user, who
            // may read its own checkout with its own git. `/proc` says
            // who this is; where it does not, the check keeps the
            // runuser line, which the machine lets through for root
            // alone.
            let me = provision::layout::effective_uid(
                &std::fs::read_to_string("/proc/self/status").unwrap_or_default(),
            );
            let target = lifecycle::Upgrade {
                host: &host(),
                repo,
                secrets,
                name,
                no_drain,
                tag,
                industry_version: industry::version(),
                me,
            };
            // The clock is passed unread.
            lifecycle::upgrade(&runner, &backend, s, target, now, &mut say).await
        }
        Op::Drain => {
            lifecycle::forget_upgrade_drain(&runner, name, &mut say);
            lifecycle::drain_held(
                &runner,
                &backend,
                name,
                &hold,
                lifecycle::DRAIN_FOR,
                lock.take(),
                &mut say,
            )
            .await
            .map_err(lifecycle::Stop::Failed)
        }
        Op::Undrain => lifecycle::undrain_asked(&runner, &backend, name, lock.take(), &mut say)
            .await
            .map_err(lifecycle::Stop::Failed),
        Op::Start => lifecycle::start(&runner, name, &mut say).map_err(lifecycle::Stop::Failed),
        Op::Stop => lifecycle::stop(&runner, &backend, name, hold, &mut say)
            .await
            .map_err(lifecycle::Stop::Failed),
        Op::Destroy => lifecycle::destroy(&runner, &backend, name, delete_disk, &mut say)
            .await
            .map_err(lifecycle::Stop::Failed),
        Op::Archive => {
            // Fail closed: the archive is the whole point of the command, so
            // without it nothing runs on the machine (AGENTS.md rule 2).
            let job = match provision::Job::new(s) {
                Ok(Some(job)) => job,
                Ok(None) => {
                    log(&format!(
                        "{name}: no [archive] dir in industry.toml: the archive has nowhere to be copied"
                    ));
                    return ExitCode::from(EX_CONFIG);
                }
                Err(e) => {
                    log(&format!("{name}: stopped: {e}"));
                    return ExitCode::from(EX_FAILED);
                }
            };
            let dir = &job.dir;
            let size = match s.factories.get(name).map(|f| &f.limits) {
                Some(size) => size,
                None => {
                    log(&format!("{name}: no size in the settings"));
                    return ExitCode::from(EX_FAILED);
                }
            };
            let m = provision::create::Machine {
                name,
                user,
                image,
                cpus: size.cpus,
                memory_gib: size.memory_gib,
            };
            // One run per project, the same way millwright takes its lock:
            // the cursor is read, moved and written by this command alone,
            // and "each cycle is copied once" is only true while one run of
            // a project holds it. 75: try again later, as for a transient
            // failure, since the other run is doing the same work.
            let _lock = match provision::archive_lock(dir, name) {
                Ok(l) => l,
                Err(settings::Locked::Held(path)) => {
                    log(&format!(
                        "{name}: another archive holds {path}; only one may copy {name}'s history"
                    ));
                    return ExitCode::from(EX_BUSY);
                }
                Err(settings::Locked::Failed(e)) => {
                    log(&format!("{name}: stopped: {e}"));
                    return ExitCode::from(EX_FAILED);
                }
            };
            // The export of a factory's history takes longer than a command:
            // the archive gives it, and the copy down, bounds of their own.
            let now = u64::try_from(now()).unwrap_or(0);
            provision::archive(&runner, &m, &job, now, &mut say).map_err(lifecycle::Stop::Failed)
        }
    };
    note(&match &done {
        Ok(()) => said,
        Err(
            lifecycle::Stop::Settings(e) | lifecycle::Stop::Usage(e) | lifecycle::Stop::Failed(e),
        ) => format!("stopped: {e}"),
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        // 78, as for any setting or flag value industry cannot use: it
        // refused before it wrote anything or touched a machine.
        Err(lifecycle::Stop::Settings(e)) => {
            log(&format!("{name}: stopped: {e}"));
            ExitCode::from(EX_CONFIG)
        }
        // 64: a flag these settings do not allow, refused before anything
        // is asked or touched.
        Err(lifecycle::Stop::Usage(e)) => {
            log(&format!("{name}: stopped: {e}"));
            ExitCode::from(EX_USAGE)
        }
        Err(lifecycle::Stop::Failed(e)) => {
            log(&format!("{name}: stopped: {e}"));
            ExitCode::from(EX_FAILED)
        }
    }
}

/// `industry om intake`: tehas-om's drafts filed on each factory with
/// `[om]` (spec `2026-11-21-om-intake.md`), through the adapter's site of
/// each repository. 78 before GitHub is touched
/// for settings or secrets; 1 when a draft or a call failed.
async fn om_intake(repo: &Path, state: &Path, secrets: &Path) -> ExitCode {
    let loaded = match first_settings(repo) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let s = &loaded.settings;
    if let Err(e) = std::fs::create_dir_all(state) {
        log(&format!("{}: {e}", state.display()));
        return ExitCode::from(EX_CONFIG);
    }
    let _lock = match settings::lock_as(state, industry::om::LOCK) {
        Ok(l) => l,
        Err(settings::Locked::Held(path)) => {
            log(&format!(
                "om: another run holds {path}; leaving it to that one"
            ));
            return ExitCode::SUCCESS;
        }
        Err(settings::Locked::Failed(e)) => {
            log(&e);
            return ExitCode::from(EX_FAILED);
        }
    };
    let mut say = |line: &str| log(&format!("om: {line}"));
    match industry::om::once(s, repo, state, secrets, &mut say).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(EX_FAILED),
        Err(industry::om::Stop::Settings(e)) => {
            say(&e);
            ExitCode::from(EX_CONFIG)
        }
    }
}

async fn millwright(repo: &Path, state: &Path, secrets: &Path) -> ExitCode {
    let loaded = match first_settings(repo) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let s = &loaded.settings;
    if let Err(e) = std::fs::create_dir_all(state) {
        log(&format!("{}: {e}", state.display()));
        return ExitCode::from(EX_CONFIG);
    }
    let _lock = match settings::lock_as(state, industry::millwright::LOCK) {
        Ok(l) => l,
        Err(settings::Locked::Held(path)) => {
            log(&format!(
                "millwright: another run holds {path}; leaving it to that one"
            ));
            return ExitCode::SUCCESS;
        }
        Err(settings::Locked::Failed(e)) => {
            log(&e);
            return ExitCode::from(EX_FAILED);
        }
    };
    let mut say = |line: &str| log(&format!("millwright: {line}"));
    match industry::millwright::once(s, repo, secrets, &mut say).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(EX_FAILED),
        Err(industry::millwright::Stop::Settings(e)) => {
            say(&e);
            ExitCode::from(EX_CONFIG)
        }
        Err(industry::millwright::Stop::Failed(e)) => {
            say(&format!("failed: {e}"));
            ExitCode::from(EX_FAILED)
        }
    }
}

/// What a run does that finds another at work on the workshop's container.
#[derive(Clone, Copy, Debug)]
enum Turn {
    /// It ends.
    Now,
    /// It waits for its turn, as the one that an upgrade starts does.
    Waits,
}

/// The lock of the workshop's container for the run `command`, or how that run
/// ends without it.
fn the_container(
    l: &provision::layout::Layout,
    command: &str,
    turn: Turn,
    say: &mut impl FnMut(&str),
) -> Result<service_containers::workshop::Alone, ExitCode> {
    use service_containers::workshop::{Stop, TURN, alone, in_turn};
    let held = match turn {
        Turn::Waits => in_turn(l, command, TURN, say),
        Turn::Now => alone(l, command),
    };
    held.map_err(|stop| {
        let (Stop::Settings(why) | Stop::Failed(why)) = stop;
        say(&format!("stopped: {why}"));
        ExitCode::from(EX_FAILED)
    })
}

/// The folder of the credentials that a service manager gave this unit.
fn credentials_folder() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(l) = tests::host() {
        return Some(l.root.join("credentials"));
    }
    std::env::var_os("CREDENTIALS_DIRECTORY").map(PathBuf::from)
}

/// `workshop create`: 78 for a setting or secret, before anything is touched.
/// The settings and the secrets are read once the container is this run's.
fn workshop_create<R: provision::create::Runner>(
    runner: &R,
    repo: &Path,
    secrets: &Path,
    skills: &Path,
    turn: Turn,
    new_gate_key: bool,
) -> ExitCode {
    let l = host();
    let mut say = |line: &str| log(&format!("workshop: {line}"));
    let alone = match the_container(&l, "workshop create", turn, &mut say) {
        Ok(alone) => alone,
        Err(code) => return code,
    };
    let loaded = match first_settings(repo) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    // The gate's forced command names the settings by an absolute path.
    let repo = match repo.canonicalize() {
        Ok(r) => r,
        Err(e) => {
            log(&format!("{}: {e}", repo.display()));
            return ExitCode::from(EX_CONFIG);
        }
    };
    // The host's record of the skills repositories is the host's to read.
    let installed = industry_host::installed(skills);
    let skills = service_containers::workshop::Skills {
        dir: skills,
        installed: &installed,
    };
    let credentials = credentials_folder();
    let read =
        || industry_host::creds::keys_now(runner, &l, &repo, secrets, credentials.as_deref());
    let renews = industry_host::creds::renews(runner, &l, secrets, credentials.as_deref());
    let renews = match renews {
        Ok(renews) => renews,
        Err(e) => {
            say(&e);
            return ExitCode::from(EX_CONFIG);
        }
    };
    let keys = service_containers::workshop::Keys::under(&alone, &read);
    let given = service_containers::workshop::FromHost {
        l: &l,
        loaded: &loaded,
        repo: &repo,
        keys: match &renews {
            Some(renew) => keys.renewed_by(&**renew),
            None => keys,
        },
        skills,
        new_gate_key,
    };
    match service_containers::workshop::create(runner, &given, &mut say) {
        Ok(()) => {
            say("workshop's container is up to date");
            ExitCode::SUCCESS
        }
        Err(service_containers::workshop::Stop::Settings(e)) => {
            e.lines().for_each(&mut say);
            ExitCode::from(EX_CONFIG)
        }
        Err(service_containers::workshop::Stop::Failed(e)) => {
            say(&format!("stopped: {e}"));
            ExitCode::from(EX_FAILED)
        }
    }
}

/// The entries of `names`, or of every annex of the registry when it is
/// empty, for a run of `annex apply`; or what refuses the run, asked of every
/// one of them before anything of the host is touched (#3223).
///
/// A name the code has an entry for is taken as it is, with no settings
/// read: its kept sets go before the load, whatever that load then says. Any
/// other name is the settings' to know, so there a load that refuses stops
/// the run here. With no name a load that refuses leaves the built-in ones,
/// for the same reason.
fn annexes_of(
    names: &[&str],
    repo: &Path,
) -> Result<Vec<settings::view::annex::Spec>, Vec<String>> {
    use settings::view::annex::{Registry, spec};
    let known: Vec<_> = names.iter().filter_map(|n| spec(n).copied()).collect();
    if !names.is_empty() && known.len() == names.len() {
        return Ok(known);
    }
    let (registry, mut refused): (_, Vec<String>) =
        match provision::layout::load_settings(&host(), repo) {
            Ok(loaded) => (loaded.settings.registry.clone(), Vec::new()),
            Err(_) if names.is_empty() => (Registry::default(), Vec::new()),
            Err(problems) => {
                // What the settings register is not known here, so only a name
                // that can be no annex's has a word of its own.
                let mut refused = problems.0;
                let bad = names.iter().filter(|n| !settings::is_name(n));
                refused.extend(bad.filter_map(|n| Registry::default().refused(n)));
                return Err(refused);
            }
        };
    let specs = if names.is_empty() {
        registry.to_vec()
    } else {
        refused.extend(names.iter().filter_map(|n| registry.refused(n)));
        names
            .iter()
            .filter_map(|n| registry.spec(n).copied())
            .collect()
    };
    let cannot: Vec<String> = specs
        .iter()
        .filter_map(service_containers::annex_not_run)
        .collect();
    // One annex that cannot run stops a run of them all, so the ones that
    // can are named: each still goes by its own name.
    if names.is_empty() && !cannot.is_empty() {
        let runs = specs
            .iter()
            .filter(|s| service_containers::annex_not_run(s).is_none());
        refused.extend(cannot);
        refused.extend(runs.map(|s| {
            format!(
                "nothing was applied; industry annex apply {} still works by its name",
                s.name
            )
        }));
    } else {
        refused.extend(cannot);
    }
    if refused.is_empty() {
        Ok(specs)
    } else {
        Err(refused)
    }
}

/// `annex apply`: each annex of `names`, or every one when it is empty, by
/// the registry's one recipe, in the registry's order; the first that does
/// not end well ends the command with its status. The recipe is generic and the registry holds every
/// annex's own data, so no annex is named here (#2527 A2).
///
/// Every kept vouched set of every annex of the run goes before the
/// settings are loaded: a run the load refuses (78) keeps no set, and
/// neither keeps one an annex refused earlier in the loop (#2527 A2).
/// Each annex's view copy in the workshop's container goes with them,
/// whether the workshop runs or is stopped, so a run refused after that
/// clear leaves no copy of a release it did not vouch for served either;
/// when that clear itself fails the run stops here and says so, and the
/// workshop serves the old copy only while its set names the tag the
/// settings pin (#2528). Every machine is reached through
/// `runner`, the host's own outside the tests, which give a fake.
fn annex_apply<R: provision::create::Runner>(
    runner: &R,
    names: &[&str],
    repo: &Path,
    secrets: &Path,
) -> ExitCode {
    let refused = |refused: Vec<String>| {
        refused.iter().for_each(|p| log(p));
        ExitCode::from(EX_CONFIG)
    };
    // A name that cannot be applied is told so whoever is at work, and what is
    // done goes by the settings of when the container is this run's.
    if let Err(why) = annexes_of(names, repo) {
        return refused(why);
    }
    let l = host();
    // It writes in the workshop's container and in the annexes' own, and keeps
    // what it read for as long as a download takes.
    let alone = match the_container(&l, "annex apply", Turn::Now, &mut |line| log(line)) {
        Ok(alone) => alone,
        Err(code) => return code,
    };
    let specs = match annexes_of(names, repo) {
        Ok(specs) => specs,
        Err(why) => return refused(why),
    };
    // The plugin list is guarded against the kept sets before they go:
    // an entry naming a plugin an annex embeds has no entry of its own
    // (#2527 A3). This is the first look only: the walk below takes these
    // sets away, so the guard that holds is the recipe's, against the set
    // each run vouches for ([`annex_apply_one`]). The settings are read
    // silently here: a load that refuses is said, and refused, by the
    // recipe's own load below.
    let list_refused = plugin_list_refused(&l, repo);
    // The walk goes over every annex of the run before the refusal: an
    // annex whose clear refuses leaves the sets of the annexes after it
    // gone all the same, and the run is refused after the walk.
    let mut refused = false;
    for spec in &specs {
        if let Err(e) = service_containers::annex_clear_kept(&l, spec) {
            log(&format!("{}: stopped: {e}", spec.name));
            refused = true;
        }
        let name = spec.name;
        let mut say = |line: &str| log(&format!("{name}: {line}"));
        if let Err(e) = service_containers::annex_clear_view(runner, spec, &mut say) {
            say(&format!("stopped: {e}"));
            refused = true;
        }
    }
    if refused {
        return ExitCode::from(EX_FAILED);
    }
    if !list_refused.is_empty() {
        list_refused.iter().for_each(|p| log(p));
        return ExitCode::from(EX_CONFIG);
    }
    // Those the settings no longer have, or have at another slot, come first,
    // as one that is applied below may have the old slot of one. A load that
    // refuses is said by the recipe's own load.
    if let Ok(loaded) = provision::layout::load_settings(&l, repo)
        && let Err(e) =
            service_containers::annex_gone(runner, &l, &alone, &loaded, &mut |line| log(line))
    {
        use service_containers::workshop::Stop;
        let (Stop::Settings(why) | Stop::Failed(why)) = &e;
        log(&format!("stopped: {why}"));
        return ExitCode::from(match e {
            Stop::Settings(_) => EX_CONFIG,
            Stop::Failed(_) => EX_FAILED,
        });
    }
    for spec in specs {
        let code = annex_apply_one(runner, &alone, &spec, repo, secrets);
        if code != ExitCode::SUCCESS {
            return code;
        }
    }
    ExitCode::SUCCESS
}

/// What the `[[plugin]]` list of the settings copy `repo` is refused for
/// against the kept vouched sets, said by [`industry_host::plugin_list_refused`]
/// (#2527 A3). The settings are read silently: this guard runs before the
/// kept sets go and before the load that says its own problems, and a
/// load that refuses skips the guard: that load refuses the run below
/// with every problem named, after the sets are gone.
fn plugin_list_refused(l: &provision::layout::Layout, repo: &Path) -> Vec<String> {
    let Ok(loaded) = provision::layout::load_settings(l, repo) else {
        return Vec::new();
    };
    industry_host::plugin_list_refused(l, &loaded.settings, repo)
}

/// One annex of the registry, by the recipe it is applied by: 78 for a
/// setting, a secret, the release key, a release whose declaration does
/// not fit the APIs this industry serves, or a release that embeds a
/// plugin the `[[plugin]]` list names, before any machine. The names of
/// the list go to the recipe, which reads them against the set the run
/// vouches for, before that set is written (#2527 A3, the trust guard).
fn annex_apply_one<R: provision::create::Runner>(
    runner: &R,
    alone: &service_containers::workshop::Alone,
    spec: &settings::view::annex::Spec,
    repo: &Path,
    secrets: &Path,
) -> ExitCode {
    let loaded = match first_settings(repo) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let plugin_list = match industry_host::plugin_list(loaded.dir()) {
        Ok(names) => names,
        Err(e) => {
            log(&e);
            return ExitCode::from(EX_CONFIG);
        }
    };
    let l = host();
    let name = spec.name;
    let mut say = |line: &str| log(&format!("{name}: {line}"));
    let credentials = credentials_folder();
    let read = || {
        industry_host::creds::keys_now(
            runner,
            &l,
            loaded.checkout(),
            secrets,
            credentials.as_deref(),
        )
    };
    match service_containers::annex_create(
        runner,
        &l,
        &loaded,
        service_containers::workshop::Keys::under(alone, &read),
        service_containers::AnnexPair {
            industry_version: industry::version(),
            served_apis: industry::SERVED_APIS,
            plugin_list: &plugin_list,
            answer_retries: service_containers::ANNEX_ANSWER_RETRIES,
        },
        spec,
        &mut say,
    ) {
        Ok(()) => {
            say(&format!("{} is up to date", spec.guide));
            ExitCode::SUCCESS
        }
        Err(service_containers::workshop::Stop::Settings(e)) => {
            e.lines().for_each(&mut say);
            ExitCode::from(EX_CONFIG)
        }
        Err(service_containers::workshop::Stop::Failed(e)) => {
            say(&format!("stopped: {e}"));
            ExitCode::from(EX_FAILED)
        }
    }
}

/// The workshop's request, run when the gate allows it. Each request leaves one
/// line on stderr and the same line in the host's journal (`journalctl -t
/// industry-millwright-gate`): the request and its outcome, never the
/// environment. A drain, an undrain and live leave a `started` line first,
/// since they wait. What a drain says while it waits, a read of the disk and
/// what the cleaner removed go to stdout, for the workshop to read.
async fn gate(repo: &Path, state: Option<&Path>) -> ExitCode {
    use industry::gate::{Gated, REFUSED, parse, shown};
    let record = |line: &str| {
        journal(provision::GATE, "industry millwright-gate", line);
    };
    // One factory's files refuse only the requests that name it.
    let loaded = match provision::layout::load_settings_each(&host(), repo) {
        Ok(loaded) => loaded,
        Err(problems) => {
            record(&format!(
                "stopped: the settings are malformed: {}",
                problems.0.join("; ")
            ));
            return ExitCode::from(EX_CONFIG);
        }
    };
    let s = &loaded.settings;
    let Some(workshop) = &s.workshop else {
        record(&format!(
            "stopped: no [workshop] in {}/industry.toml",
            repo.display()
        ));
        return ExitCode::from(EX_CONFIG);
    };
    // A missing variable is a request for nothing, refused like any other.
    let command = std::env::var("SSH_ORIGINAL_COMMAND").unwrap_or_default();
    let request = match parse(&command, workshop) {
        Ok(r) => r,
        Err(e) => {
            record(&e);
            return ExitCode::from(REFUSED);
        }
    };
    let asked = shown(&command);
    if let Some(name) = request.factory()
        && let Some(problems) = s.refused.get(name)
    {
        record(&format!(
            "{asked}: stopped: factories/{name} is refused: {}",
            problems.join("; ")
        ));
        return ExitCode::from(EX_CONFIG);
    }
    let Backend::Incus { user, project, .. } = &s.backend;
    let backend = Incus {
        user: user.clone(),
        project: project.clone(),
    };
    // The drain and hold notes are machine config too: the gate asks the
    // port for the same project the backend does, so a note the gate set
    // is a note the factory commands read back.
    let runner = provision::create::OnProject::new(project.clone());
    let mut said = String::new();
    let mut say = |line: &str| {
        let text = format!("{}\n", provision::plain(line));
        provision::tell(std::io::stdout(), &text);
        said = line.to_owned();
    };
    let lock = match &request {
        Gated::Drain(name) | Gated::Undrain(name) => match lifecycle::drain_lock(&host(), name) {
            Ok(lock) => lock,
            Err(e) => {
                let (why, code) = locked_out(e, true);
                record(&format!("{asked}: stopped: {why}"));
                return ExitCode::from(code);
            }
        },
        _ => None,
    };
    let done = match &request {
        Gated::Status => {
            let Some(state) = state else {
                record(&format!("{asked}: stopped: status needs --state"));
                return ExitCode::from(EX_CONFIG);
            };
            return match status_json(state, Some(s), &runner) {
                Ok(text) => {
                    show(&text);
                    record(&format!("{asked}: printed the status"));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    record(&format!("{asked}: failed: {e}"));
                    ExitCode::from(EX_FAILED)
                }
            };
        }
        Gated::Usage(name) => {
            let stamp = match utc_of(now()) {
                Ok(stamp) => stamp,
                Err(code) => return code,
            };
            return match usage_json(s.gateway.as_ref(), state, stamp, name) {
                Ok(text) => {
                    println!("{text}");
                    record(&format!("{asked}: printed the usage"));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    record(&format!("{asked}: stopped: {e}"));
                    ExitCode::from(EX_CONFIG)
                }
            };
        }
        Gated::Live => {
            let live = match live_path(s.gateway.as_ref(), state) {
                Ok(path) => path,
                Err(e) => {
                    record(&format!("{asked}: stopped: {e}"));
                    return ExitCode::from(EX_CONFIG);
                }
            };
            record(&format!("{asked}: started"));
            let why = live_lines(&live, industry::gate::LIVE_FOR).await;
            record(&format!("{asked}: ended: {why}"));
            return ExitCode::SUCCESS;
        }
        // Recorded before the drain waits, as live is: a chat whose session
        // ends while a cycle runs leaves the request on the host.
        Gated::Drain(name) => {
            record(&format!("{asked}: started"));
            lifecycle::forget_upgrade_drain(&runner, name, &mut say);
            let note = provision::Hold {
                since: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
                by: provision::CHAT.to_owned(),
                reason: None,
                stopped: false,
            };
            lifecycle::drain_held(
                &runner,
                &backend,
                name,
                &note,
                lifecycle::DRAIN_FOR,
                lock,
                &mut say,
            )
            .await
        }
        Gated::Undrain(name) => {
            record(&format!("{asked}: started"));
            lifecycle::undrain_asked(&runner, &backend, name, lock, &mut say).await
        }
        Gated::Hold(name) => {
            return match provision::hold_read(&runner, name) {
                Ok(note) => {
                    let line = provision::shown(note.as_ref());
                    println!("{line}");
                    record(&format!("{asked}: {line}"));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    record(&format!("{asked}: failed: {e}"));
                    ExitCode::from(EX_FAILED)
                }
            };
        }
        Gated::Api(name) => {
            let factory = provision::Factory::new(&backend, name);
            return pass_through(factory.api().await, &asked, record);
        }
        Gated::Disk { name, full } => {
            use provision::read_disk;
            return match read_disk(&backend, name, *full).await {
                Ok(lines) => {
                    for l in &lines {
                        show(l);
                    }
                    record(&format!("{asked}: done"));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    record(&format!("{asked}: failed: {e}"));
                    ExitCode::from(EX_FAILED)
                }
            };
        }
        Gated::Clean { name, dry_run } => {
            return pass_through(backend.clean(name, *dry_run).await, &asked, record);
        }
        Gated::FactoryStatus(name) => {
            let factory = provision::Factory::new(&backend, name);
            return pass_through(factory.status().await, &asked, record);
        }
        Gated::IssueHistory { name, issue } => {
            // The gate's parse took only a number this builds arguments for.
            let factory = provision::Factory::new(&backend, name);
            let Some(issue_history) = factory.history_issue(*issue) else {
                record(&format!("{asked}: refused: not an issue number"));
                return ExitCode::from(industry::gate::REFUSED);
            };
            return pass_through(issue_history.run().await, &asked, record);
        }
        Gated::PluginSkills { name, chat } => {
            return gate_plugin_skills(&backend, name, *chat, &asked, record).await;
        }
        Gated::Answer { name, ask } => {
            return gate_answer(&backend, name, ask, &asked, record).await;
        }
        Gated::Question { name, issue } => {
            return gate_question(&backend, name, *issue, &asked, record).await;
        }
        Gated::AnswerWords { name, issue, by } => {
            let ask = match gate_words(*issue, by) {
                Ok(ask) => ask,
                Err(why) => {
                    record(&format!("{asked}: refused: {why}"));
                    return ExitCode::from(industry::gate::REFUSED);
                }
            };
            return gate_answer(&backend, name, &ask, &asked, record).await;
        }
        Gated::PluginApprove { name, .. } => {
            // The word is the gate's, the command it runs is the
            // factory's, and that command is still being built
            // (tehas-factory#3301): nothing of a commit runs before its
            // approval, so a gate that cannot hand one over refuses,
            // never passes it by. A factory without the plugin fleet
            // word takes no approval at all, and the refusal says so
            // ([`industry::gate::plugin_approve_refused`]). The `dist/`
            // hash and the account id come from the code record, never
            // from the request (spec `2026-12-07-plugin-page.md`, "What
            // each factory runs").
            let factory = provision::Factory::new(&backend, name);
            return match factory.api_read().await {
                Ok(api) => {
                    record(&format!(
                        "{asked}: refused: {}",
                        industry::gate::plugin_approve_refused(&api)
                    ));
                    ExitCode::from(industry::gate::REFUSED)
                }
                Err(e) => {
                    record(&format!("{asked}: failed: {e}"));
                    ExitCode::from(EX_FAILED)
                }
            };
        }
        Gated::Order(name) | Gated::OrderClear(name) | Gated::OrderSet { name, .. } => {
            // The gate's parse took only lists this builds arguments for.
            let factory = provision::Factory::new(&backend, name);
            let Some(order) = request.order_ask().and_then(|ask| factory.order(&ask)) else {
                record(&format!("{asked}: refused: tehas would refuse this order"));
                return ExitCode::from(industry::gate::REFUSED);
            };
            return pass_through(order.run().await, &asked, record);
        }
    };
    match done {
        Ok(()) => {
            record(&format!("{asked}: {said}"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            record(&format!("{asked}: failed: {e}"));
            ExitCode::from(EX_FAILED)
        }
    }
}

/// What a command on the machine printed, for the workshop, and its exit status,
/// which the cleaner's 3 (another run holds its lock) makes worth keeping.
fn pass_through(
    out: std::io::Result<provision::Output>,
    asked: &str,
    record: impl Fn(&str),
) -> ExitCode {
    match out {
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stdout);
            print!("{}", provision::plain(&said));
            if out.status == Some(0) {
                record(&format!("{asked}: done"));
                return ExitCode::SUCCESS;
            }
            record(&format!("{asked}: failed: {}", out.failure()));
            ExitCode::from(out.status.map_or(1, |s| s.clamp(1, 255) as u8))
        }
        Err(e) => {
            record(&format!("{asked}: failed: {e}"));
            ExitCode::from(EX_FAILED)
        }
    }
}

/// The gate's `factory plugin-skills <p> --chat <c>`: the factory's answer
/// as tehas printed it, or no skills for a factory without the feature or
/// the command. That is settled here, since the gate's own 78 and 64 mean
/// something else to the workshop.
async fn gate_plugin_skills(
    backend: &impl provision::Backend,
    name: &str,
    chat: factory_api::ChatHost,
    asked: &str,
    record: impl Fn(&str),
) -> ExitCode {
    let factory = provision::Factory::new(backend, name);
    let out = match factory.plugin_skills(chat).await {
        Ok(out) => out,
        Err(e) => {
            record(&format!("{asked}: failed: {e}"));
            return ExitCode::from(EX_FAILED);
        }
    };
    let code = out.status.unwrap_or(-1);
    match factory_api::PluginSkills::read(code, &out.stdout, chat) {
        Ok(skills) => {
            show(&serde_json::to_string(&skills).unwrap_or_default());
            record(&format!("{asked}: {} skills", skills.skills.len()));
            ExitCode::SUCCESS
        }
        Err(e) => {
            let why = if code == 0 { e } else { out.failure() };
            record(&format!("{asked}: failed: {why}"));
            ExitCode::from(EX_FAILED)
        }
    }
}

/// The gate's `factory answer <p> <n> <choice> --by <login>`: what the
/// factory's `tehas answer` said, settled here as an `AnswerOutcome` and
/// printed as one line, exit 0, since tehas's 78, 64 and 3 mean something
/// else from the gate. An exit tehas does not name, or an answer that is not
/// the one asked, exits 1 and prints nothing: the workshop takes nothing as
/// recorded that tehas did not say it recorded.
async fn gate_answer(
    backend: &impl provision::Backend,
    name: &str,
    ask: &factory_api::factory::AnswerAsk,
    asked: &str,
    record: impl Fn(&str),
) -> ExitCode {
    let factory = provision::Factory::new(backend, name);
    let outcome = factory.answer(ask).run_answer(ask).await;
    match outcome.and_then(|o| {
        serde_json::to_string(&o)
            .map(|text| (o, text))
            .map_err(|e| e.to_string())
    }) {
        Ok((o, text)) => {
            println!("{text}");
            let said = match o {
                factory_api::factory::AnswerOutcome::Recorded { .. } => "recorded",
                factory_api::factory::AnswerOutcome::NotAllowed => "not allowed",
                factory_api::factory::AnswerOutcome::NothingWaits => "nothing waits",
                factory_api::factory::AnswerOutcome::BadArgument => "a bad argument",
                factory_api::factory::AnswerOutcome::StoreFailed => "the store failed",
            };
            record(&format!("{asked}: {said}"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            record(&format!("{asked}: failed: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// The gate's `factory question <p> <n>`: the factory's `tehas question`,
/// run as its user, printed as the `QuestionOutcome` it settles to, exit 0.
/// Any other exit, or a question that does not read, exits 1 and prints
/// nothing, so the workshop offers no choice tehas did not.
async fn gate_question(
    backend: &impl provision::Backend,
    name: &str,
    issue: u64,
    asked: &str,
    record: impl Fn(&str),
) -> ExitCode {
    use factory_api::factory::QuestionOutcome;
    let factory = provision::Factory::new(backend, name);
    // The gate's parse took only a number this builds arguments for.
    let Some(question) = factory.question(issue) else {
        record(&format!("{asked}: refused: not an issue number"));
        return ExitCode::from(industry::gate::REFUSED);
    };
    let outcome = question.run_question(issue).await;
    match outcome.and_then(|o| {
        serde_json::to_string(&o)
            .map(|text| (o, text))
            .map_err(|e| e.to_string())
    }) {
        Ok((o, text)) => {
            show(&text);
            let said = match o {
                QuestionOutcome::Waits { question } => {
                    format!("{} choices", question.choices().len())
                }
                QuestionOutcome::NothingWaits => "nothing waits".to_owned(),
            };
            record(&format!("{asked}: {said}"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            record(&format!("{asked}: failed: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// The answer in words the gate's standard input holds, for `issue` by
/// `by`: UTF-8, not empty, at most `factory_api::factory::TEXT_MAX` bytes,
/// as tehas takes it. One byte more is read only to tell that it is over.
fn gate_words(issue: u64, by: &str) -> Result<factory_api::factory::AnswerAsk, String> {
    use std::io::Read as _;
    let max = factory_api::factory::TEXT_MAX;
    let mut words = Vec::new();
    std::io::stdin()
        .take(max as u64 + 1)
        .read_to_end(&mut words)
        .map_err(|e| format!("the words did not read: {e}"))?;
    if words.len() > max {
        return Err(format!("the words are more than {max} bytes"));
    }
    let words = String::from_utf8(words).map_err(|_| "the words are not UTF-8".to_owned())?;
    factory_api::factory::AnswerAsk::new(issue, factory_api::factory::Choice::Text(words), by)
        .ok_or_else(|| "no words came".to_owned())
}

/// What `industry status --state DIR --json` prints, on the gate's
/// settings and runner: the parts' view lists come from the workshop's
/// own state, read on the machine port.
fn status_json<R: provision::create::Runner>(
    state: &Path,
    settings: Option<&Settings>,
    runner: &R,
) -> Result<String, String> {
    industry_loop::load_status(state).map(|snapshot| {
        let skills = provision::layout::Layout::system().skills();
        let installed = industry_host::installed(&skills);
        let mut view = industry_loop::status::view(snapshot, installed);
        view.view_lists = industry_host::load_view_lists(runner, settings);
        let plugins = annex_plugins(settings);
        let annexes = industry_host::annexes(settings, &view.view_lists, &plugins);
        view.annexes = industry_host::with_doors(runner, settings, annexes);
        json_value(&view, None)
    })
}

/// Each registered annex with the plugins it embeds, as `industry status`
/// lists them beside its release (#2527 A3): the kept vouched set of the
/// release the settings pin, read by the one function of the annex module.
/// The digests are the set's own, never recomputed, and `delivered` is
/// false for all of them until A4 says what the factories run. A missing
/// set names no plugins; a set that is there and does not read lists none
/// and gives its fault, which the view itself shows beside the annex, so
/// a reader tells it from a release that embeds nothing; it is said at
/// this edge too, and the status keeps printing.
fn annex_plugins(s: Option<&Settings>) -> Vec<(String, Result<Vec<wire::AnnexPlugin>, String>)> {
    let Some(s) = s else {
        return Vec::new();
    };
    let l = host();
    s.registry
        .iter()
        .filter_map(|spec| {
            let annex = settings::view::annex::registered(s, spec.name)?;
            let tag = annex.release.as_ref().map(|r| r.tag.clone())?;
            let dir = service_containers::annex_releases(&l, spec);
            let read = match service_containers::annex_kept_plugins(&dir, spec.name, &tag) {
                Ok(kept) => Ok(kept
                    .into_iter()
                    .map(|k| wire::AnnexPlugin {
                        name: k.name,
                        digest: k.digest,
                        delivered: false,
                    })
                    .collect::<Vec<_>>()),
                Err(e) => {
                    log(&format!(
                        "{}: the kept vouched set does not read: {e}",
                        spec.name
                    ));
                    Err(e)
                }
            };
            match read {
                Ok(plugins) if plugins.is_empty() => None,
                read => Some((spec.name.to_owned(), read)),
            }
        })
        .collect()
}

/// What the gate's `usage --json <project>` prints, of `name` alone. A
/// failure here is a setup that does not work, never an idle mesh, so nothing
/// is printed.
fn usage_json(
    gateway: Option<&settings::Gateway>,
    state: Option<&Path>,
    now: DateTime<Utc>,
    name: &str,
) -> Result<String, String> {
    let gateway = gateway.ok_or("no [gateway] in the settings")?;
    let records = usage::records_path(gateway.records.as_deref(), state)?;
    industry_loop::check_records(&records, state)?;
    let answer = industry_loop::answer_at(&records, now, name)?;
    Ok(serde_json::to_string(&answer).expect("an answer is JSON"))
}

/// `live.json`, beside the records file.
fn live_path(gateway: Option<&settings::Gateway>, state: Option<&Path>) -> Result<PathBuf, String> {
    let gateway = gateway.ok_or("no [gateway] in the settings")?;
    let records = usage::records_path(gateway.records.as_deref(), state)?;
    Ok(records.with_file_name("live.json"))
}

/// A line of `live --json` a second, read from `live`, until the reader goes
/// or `run_for` has passed; then why it ended. Each line is flushed, so
/// the workshop sees it as it comes.
async fn live_lines(live: &Path, run_for: std::time::Duration) -> &'static str {
    use std::io::Write;
    let until = tokio::time::Instant::now() + run_for;
    let mut ticks = tokio::time::interval(std::time::Duration::from_secs(1));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        if tokio::time::Instant::now() >= until {
            return "its hour is up";
        }
        let text = tokio::fs::read_to_string(live).await.ok();
        let line = usage::live_line(text.as_deref(), Utc::now());
        let line = serde_json::to_string(&line).expect("a line is JSON");
        let mut out = std::io::stdout().lock();
        if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
            return "the reader went away";
        }
    }
}

/// Said while the vendored kit's words lack the fleet word, as the push then
/// gives no factory a plugin ([`provision::create::plugin_push`]).
const NO_PLUGINS_YET: &str = "this release of industry gives no factory a plugin yet";

/// What a disable of plugin `name` changed: the factories `off` it was on
/// for, and those of `named` that had it off already.
fn off_for(name: &str, off: &[String], named: &[String]) -> Vec<String> {
    let mut lines = vec![format!("plugin {name}: off for {}", off.join(", "))];
    let mut already: Vec<&str> = named
        .iter()
        .filter(|f| !off.contains(f))
        .map(String::as_str)
        .collect();
    already.sort_unstable();
    already.dedup();
    if !already.is_empty() {
        lines.push(format!("off already for {}", already.join(", ")));
    }
    lines
}

/// What takes a plugin off the factories `off` once the settings have it so,
/// by the kit's `words`.
fn after_a_disable(off: &[String], words: &[&str]) -> Vec<String> {
    if !words.contains(&factory_api::PLUGIN_FLEET) {
        return vec![format!(
            "{NO_PLUGINS_YET}, so there is nothing to do on one"
        )];
    }
    off.iter()
        .map(|f| format!("it stays on until {f} is pushed again: {}", push_again(f)))
        .collect()
}

/// What brings a change of a plugin to the factories it is on for, by the
/// kit's `words`.
fn after_a_change(on: &[String], words: &[&str]) -> Vec<String> {
    if !words.contains(&factory_api::PLUGIN_FLEET) {
        return vec![format!("{NO_PLUGINS_YET}, so this has no effect on one")];
    }
    on.iter()
        .map(|f| {
            format!(
                "what runs on {f} stays as it is until {f} is pushed again: {}",
                push_again(f)
            )
        })
        .collect()
}

/// The commands that push factory `f` again.
fn push_again(f: &str) -> String {
    format!(
        "once that is merged and the host has pulled it, `sudo industry factory drain {f}`, `sudo industry factory create {f}`, then `sudo industry factory undrain {f}`; a create that refuses the tag names the way"
    )
}

/// `plugin enable` and `plugin update`. What a person says yes to is shown on
/// standard error, so the question is put where that and standard input are
/// both a terminal, and nowhere else.
fn plugin_change(repo: &Path, order: &provision::PluginOrder) -> ExitCode {
    use nix::sys::termios::{FlushArg, tcflush};
    use provision::{PluginStop as Stop, change_plugin};
    use std::io::IsTerminal;
    let mut asked = || {
        // What was typed before the question answers none.
        let empty = tcflush(std::io::stdin(), FlushArg::TCIFLUSH);
        eprint!("industry: write this into industry.toml? Type yes: ");
        let mut answer = String::new();
        let read = std::io::stdin().read_line(&mut answer);
        empty.is_ok() && read.is_ok() && answer.trim_end_matches(['\r', '\n']) == "yes"
    };
    let terminal = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let ask = terminal.then_some(&mut asked as &mut dyn FnMut() -> bool);
    let system = provision::create::System;
    let words = factory_api::kit_words();
    let (why, code) = match change_plugin(&system, repo, order, &words, ask, &mut |l| log(l)) {
        Ok(None) => return ExitCode::SUCCESS,
        Ok(Some(on)) => {
            log(&format!("plugin {}: changed in industry.toml", order.name));
            after_a_change(&on, &words).iter().for_each(|l| log(l));
            log("review it with git diff and open a pull request");
            return ExitCode::SUCCESS;
        }
        Err(Stop::Settings(why)) => (why, EX_CONFIG),
        Err(Stop::Refused(why)) => (why, EX_FAILED),
    };
    why.lines().for_each(log);
    ExitCode::from(code)
}

/// The plugins the settings list, and the factories each is on for.
fn plugin_list(repo: &Path) -> ExitCode {
    let loaded = match provision::layout::load_settings(&host(), repo) {
        Ok(loaded) => loaded,
        Err(problems) => {
            problems.to_string().lines().for_each(log);
            return ExitCode::from(EX_CONFIG);
        }
    };
    let dash = || "-".to_owned();
    let mut rows = vec![["NAME", "VERSION", "COMMIT", "ON FOR"].map(str::to_owned)];
    rows.extend(loaded.settings.plugins.iter().map(|p| {
        [
            p.name.clone(),
            p.version.clone().unwrap_or_else(dash),
            p.commit.chars().take(12).collect(),
            Some(p.factories.join(", "))
                .filter(|on| !on.is_empty())
                .unwrap_or_else(dash),
        ]
    }));
    let wide = |i: usize| rows.iter().map(|r| r[i].len()).max().unwrap_or(0);
    let (a, b, c) = (wide(0), wide(1), wide(2));
    for [name, version, commit, on] in &rows {
        println!("{name:a$}  {version:b$}  {commit:c$}  {on}");
    }
    if !factory_api::kit_words().contains(&factory_api::PLUGIN_FLEET) {
        log(NO_PLUGINS_YET);
    }
    ExitCode::SUCCESS
}

fn edit_settings(edit: &Edit, repo: &Path, change: &settings::FactoryChange) -> ExitCode {
    let done = match edit {
        Edit::Add { name, instance } => settings::add(repo, name, instance, change).map(|left| {
            for file in left {
                log(&format!(
                    "{name}: not copied: {file}, not a file a factory has"
                ));
            }
            log(&format!(
                "{name}: added in {}/factories/{name}",
                repo.display()
            ));
        }),
        Edit::Set { name } => settings::set(repo, name, change)
            .map(|path| log(&format!("{name}: changed {}", path.display()))),
        Edit::Pool {
            name,
            ceiling,
            max_wait,
            budget,
        } => settings::pool_set(repo, name, *ceiling, *max_wait, *budget)
            .map(|path| log(&format!("pool {name}: changed {}", path.display()))),
        Edit::PluginOff { name, factories } => {
            match settings::plugin_off(repo, name, factories.as_deref()) {
                Ok(off) if off.is_empty() => {
                    log(&format!("plugin {name}: off already; nothing changed"));
                    return ExitCode::SUCCESS;
                }
                off => off.map(|off| {
                    off_for(name, &off, factories.as_deref().unwrap_or_default())
                        .iter()
                        .for_each(|l| log(l));
                    after_a_disable(&off, &factory_api::kit_words())
                        .iter()
                        .for_each(|l| log(l));
                }),
            }
        }
    };
    match done {
        Ok(()) => {
            log("review it with git diff and open a pull request");
            ExitCode::SUCCESS
        }
        Err(e) => {
            for line in e.lines() {
                log(line);
            }
            // 78, as for any malformed setting: nothing was changed.
            ExitCode::from(EX_CONFIG)
        }
    }
}

/// The snapshot, and the gateway's token totals when `records` names the
/// file. A file that cannot be read stops the command: totals that are
/// missing are not totals of zero. The clock is read once, so the age of the
/// snapshot, the day and the hour of the totals are one instant. The two
/// views are put together here, so `status` stays the snapshot's own view.
fn status(state: &Path, records: Option<&Path>, repo: Option<&Path>, json: bool) -> ExitCode {
    // The settings the parts' view lists are read against: `--repo` when
    // given, malformed 78 as the gate says, and the host's own otherwise,
    // where none load quietly: no settings read names no workshop, and
    // the command says no lists rather than fail on a machine that is no
    // host.
    let settings = match repo {
        Some(repo) => match provision::layout::load_settings(&host(), repo) {
            Ok(loaded) => Some(loaded),
            Err(problems) => {
                for problem in problems.0 {
                    log(&format!("the settings are malformed: {problem}"));
                }
                // 78, as for any malformed setting: nothing was printed.
                return ExitCode::from(EX_CONFIG);
            }
        },
        None => provision::layout::load_settings(&host(), &host().settings()).ok(),
    };
    let snapshot = match industry_loop::load_status(state) {
        Ok(s) => s,
        Err(e) => {
            log(&e);
            return ExitCode::from(EX_FAILED);
        }
    };
    // The host's own record of what is installed, which the loop does not
    // keep: on a machine that is no host there is none, and nothing shows.
    let skills = provision::layout::Layout::system().skills();
    let mut view = industry_loop::status::view(snapshot, industry_host::installed(&skills));
    // The parts' view lists the workshop's list poll wrote in the
    // workshop's own state, read at this edge as the skills are, on the
    // machine port: the loop does not keep them, the poll's file says them.
    let settings = settings.as_ref().map(|loaded| &loaded.settings);
    let runner =
        provision::create::OnProject::new(industry::host::cli::want_project(None, settings));
    view.view_lists = industry_host::load_view_lists(&runner, settings);
    // Each registered annex beside its view list: the settings say where
    // it is on and its release, the kept set which plugins it embeds, the
    // list's entry whether it answered.
    let plugins = annex_plugins(settings);
    let annexes = industry_host::annexes(settings, &view.view_lists, &plugins);
    view.annexes = industry_host::with_doors(&runner, settings, annexes);
    let t = now();
    let stamp = match utc_of(t) {
        Ok(stamp) => stamp,
        Err(code) => return code,
    };
    let totals = match records {
        Some(path) => match usage::read(path, stamp) {
            Ok(t) => Some(t),
            Err(e) => {
                log(&e);
                // 78, as for a setting industry cannot use: the snapshot is
                // there and fine, the records are what did not read.
                return ExitCode::from(EX_CONFIG);
            }
        },
        None => None,
    };
    let text = if json {
        json_value(&view, totals.as_ref())
    } else {
        let mut text = industry_loop::status::render(&view, t, totals.as_ref());
        // For a person on the host alone: `--json` is what the workshop reads
        // and shows to the people of each factory.
        match industry_host::pull_refused(&pull_state(state)) {
            Ok(None) => {}
            Ok(Some(r)) => text.push_str(&format!("\nsettings pull: {}", r.why())),
            Err(e) => text.push_str(&format!("\nsettings pull: its refusal does not read: {e}")),
        }
        text
    };
    show(&text);
    ExitCode::SUCCESS
}

/// The settings pull's state folder, beside the loop's `state` (`@STATE@/pull`
/// and `@STATE@/loop` in the units).
fn pull_state(state: &Path) -> PathBuf {
    state.with_file_name("pull")
}

/// `industry queue check`: the workshop's last report on the queue of
/// `factory`, printed, and what it ends with ([`queue::code`]).
async fn queue_check(factory: &str, repo: &Path, json: bool) -> ExitCode {
    let loaded = match settings_of(repo) {
        Ok(l) => l,
        Err(code) => return code,
    };
    let settings = &loaded.settings;
    let workshop = settings.workshop.as_ref();
    if !workshop.is_some_and(|w| w.factories.iter().any(|f| f == factory)) {
        log(&format!(
            "{factory} is no factory of [workshop]: the workshop keeps no queue of it"
        ));
        return ExitCode::from(EX_CONFIG);
    }
    let (user, project) = match &settings.backend {
        settings::Backend::Incus { user, project, .. } => (user.clone(), project.clone()),
    };
    let backend = Incus { user, project };
    let probe = industry::WorkshopProbe(&backend);
    let report = industry::queue_check(&probe, factory, now()).await;
    let text = if json {
        match industry::queue_check_json(&report) {
            Ok(line) => format!("{line}\n"),
            Err(e) => {
                log(&format!("the report could not be written: {e}"));
                return ExitCode::from(EX_NOT_READ);
            }
        }
    } else {
        provision::plain(&queue::text(&report))
    };
    print!("{text}");
    ExitCode::from(queue::code(&report))
}

/// `industry status --line`: the line's record of each factory of
/// `[workshop]`, as the loop last read them, in one Markdown table.
fn status_line(state: &Path) -> ExitCode {
    let snapshot = match industry_loop::load_status(state) {
        Ok(s) => s,
        Err(e) => {
            log(&e);
            return ExitCode::from(EX_FAILED);
        }
    };
    if snapshot.lines.is_empty() {
        log("the status holds no line records: the loop reads them only with [workshop]");
        return ExitCode::from(EX_FAILED);
    }
    let columns = industry_loop::columns(&snapshot.lines);
    print!("{}", provision::plain(&queue::line::table(&columns, now())));
    ExitCode::SUCCESS
}

/// The view of the snapshot, with the totals under `usage` when the records
/// were read. `usage::Totals` owns that part's shape.
fn json_value(view: &industry_loop::status::View, totals: Option<&usage::Totals>) -> String {
    match totals {
        Some(t) => t.merged_with(view),
        None => serde_json::to_value(view).expect("a view is JSON"),
    }
    .to_string()
}

/// The clock of `now()` as a UTC instant. The gateway stamps its records in
/// UTC and the spans are cut in UTC, so the day and the hour come from the
/// same reading as the snapshot's age. A clock outside the range chrono can
/// name stops the command rather than reading the clock again and reporting
/// two different instants.
fn utc_of(t: i64) -> Result<DateTime<Utc>, ExitCode> {
    Utc.timestamp_opt(t, 0).single().ok_or_else(|| {
        log("the clock is out of range: no day or hour to total");
        ExitCode::from(EX_CONFIG)
    })
}

/// The reader of the factories' pull requests awaiting review. Each
/// factory's site is the seam's site of its repository, from the rows file
/// that names the repositories with a host. The settings hold no id of the
/// App's bot account, and the read decides by the author's login, so none
/// is given.
fn reviews_reader() -> Result<industry_loop::Reader, String> {
    let sites = port_site::sites::Sites::open()?;
    Ok(industry_loop::Reader::new(industry_loop::Wiring {
        site_of: Box::new(move |repo: &str| sites.site(repo)),
        caller: port_site::callers::LOOP,
        bridge: Arc::new(|pass| Box::pin(port_site::pass::off_runtime(pass))),
    }))
}

async fn run_loop(repo: &Path, state: &Path, secrets: Option<&Path>, once: bool) -> ExitCode {
    // Industry's own problems stop the loop before it starts; one factory's
    // refuse that factory, each turn, below.
    match provision::layout::load_settings_each(&host(), repo) {
        Ok(loaded) => loaded.settings.notes.iter().for_each(|n| log(n)),
        Err(problems) => {
            for p in &problems.0 {
                log(p);
            }
            return ExitCode::from(EX_CONFIG);
        }
    }
    if let Err(e) = std::fs::create_dir_all(state) {
        log(&format!("{}: {e}", state.display()));
        return ExitCode::from(EX_CONFIG);
    }
    let _lock = match industry_loop::lock(state) {
        Ok(l) => l,
        Err(e) => {
            log(&e);
            return ExitCode::from(EX_FAILED);
        }
    };
    let mut memory = match industry_loop::load(state) {
        Ok(saved) => {
            let mut memory = Memory::default();
            memory.saved = saved;
            memory
        }
        Err(e) => {
            log(&e);
            return ExitCode::from(EX_CONFIG);
        }
    };

    // The events the loop raises from its polls. The log listens first; the
    // snapshot keeps the newest for the workshop's /annex/obeya stream.
    let recent = industry_loop::status::Recent::default();
    let events = {
        let mut b = wire::events::Builder::new();
        b.log("log", move |e| log(&wire::events::line(e)));
        recent.listen(&mut b);
        b.build()
    };

    let mut live = industry_loop::liveness_load(state).unwrap_or_else(|e| {
        log(&format!("{e}; the liveness check starts afresh"));
        industry_loop::State::default()
    });

    // The reader of the factories' pull requests awaiting review, for
    // their `wip`. Made once, and kept with what it holds across failed
    // reads. The seam reads the rows file again on every attempt, so a
    // factory added later is found; until the reader can be made, it is
    // tried again each turn, with no network.
    let mut reader: Result<industry_loop::Reader, String> =
        Err("no secrets: the loop was started without --secrets".to_owned());

    // The settings of the last turn that set limits, for the factories a
    // later turn refuses, and the refusals said, so each is said once.
    let mut last: Option<Settings> = None;
    let mut said_refused = settings::Refused::new();

    let period = u64::try_from(industry_loop::control::PERIOD).unwrap_or(30);
    let mut interval = tokio::time::interval(Duration::from_secs(period));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = interval.tick() => {}
            _ = tokio::signal::ctrl_c() => {
                // The limits expire on their own; running cycles go on.
                log("stopped; the limits expire within 90 seconds");
                return ExitCode::SUCCESS;
            }
        }
        // The settings are read again each turn, so a merged change applies
        // without a restart. Malformed ones stop the turn: no limit is set,
        // and the ones held expire (AGENTS.md rule 2). The settings pull
        // brings no commit here that the check refuses (#3458), so this is
        // a change made in the checkout by hand, which a person is there to
        // see; the loop does not set limits from settings it no longer reads.
        let read = industry_host::unmoved(repo, || {
            provision::layout::load_settings_each(&host(), repo)
        });
        let mut loaded = match read {
            Ok(loaded) => loaded,
            Err(problems) => {
                log("the settings are malformed; no limits set this turn:");
                for p in &problems.0 {
                    log(p);
                }
                if once {
                    return ExitCode::from(EX_CONFIG);
                }
                continue;
            }
        };
        let current = &mut loaded.settings;
        if current.refused != said_refused {
            for line in industry_loop::lines(&current.refused) {
                log(&line);
            }
            said_refused.clone_from(&current.refused);
        }
        if let Err(missing) = industry_loop::keep_last(current, last.as_ref()) {
            log(&format!(
                "no limits set this turn: this loop has not loaded {} before, so what it runs cannot be counted",
                missing.join(", ")
            ));
            if once {
                return ExitCode::from(EX_CONFIG);
            }
            continue;
        }
        last = Some(current.clone());
        let Backend::Incus { user, project, .. } = &current.backend;
        let backend = Incus {
            user: user.clone(),
            project: project.clone(),
        };
        let t = now();
        let cpus = std::thread::available_parallelism()
            .map_or(0, |n| u32::try_from(n.get()).unwrap_or(u32::MAX));
        if cpus != memory.cpus {
            for (name, pool) in current.pools.iter().filter(|(_, p)| p.ceiling.is_none()) {
                log(&format!(
                    "pool {name}: no ceiling set, so {} from the machine's {cpus} CPUs",
                    pool.decision(cpus).ceiling
                ));
            }
            memory.cpus = cpus;
        }
        if reader.is_err()
            && secrets.is_some()
            && (current.factories.values().any(|f| f.wip.is_some())
                || !memory.managed_names().is_empty())
        {
            reader = reviews_reader();
        }
        let refresh = memory.managed_names();
        let busy = memory.busy_issues();
        match &mut reader {
            // Its handles stop `reviews::WITHIN` after `t`, so a GitHub
            // that does not answer never holds the limits back long enough
            // for them to expire.
            Ok(r) => {
                r.read(
                    current,
                    &mut memory.reviews,
                    &memory.running_issues,
                    &refresh,
                    &busy,
                    t,
                )
                .await;
            }
            Err(why) => {
                industry_loop::unreadable(current, &mut memory.reviews, &refresh, t, why);
            }
        }
        // The upgrades' marks are machine notes, read in the project the
        // settings name, one read for each factory: a factory under one
        // gets no limit, and one whose mark does not read is counted as
        // under one.
        let marks = provision::create::OnProject::new(match &current.backend {
            Backend::Incus { project, .. } => project.clone(),
        });
        let upgrades = current
            .factories
            .keys()
            .filter_map(|name| {
                let read = match provision::lifecycle::upgrade_marked(&marks, name) {
                    Ok(false) => return None,
                    Ok(true) => industry_loop::tick::Upgrading::Marked,
                    Err(e) => industry_loop::tick::Upgrading::Unread(e),
                };
                Some((name.clone(), read))
            })
            .collect();
        let state_dir = industry_loop::tick::StateDir {
            path: state,
            disk: provision::disk::hold_beside(state, t),
            upgrades,
        };
        // The budgets' totals, from the gateway's `usage.db` beside its
        // records (the loop runs as the gateway's user, so it can).
        for line in tick(
            &backend,
            current,
            Some(state_dir),
            &industry_loop::UsageDb,
            &mut memory,
            t,
        )
        .await
        {
            log(&line);
        }
        // Off the turn: a slow ask delays no limit, of this turn or the
        // next. A later turn keeps the answers; one turn waits for them.
        industry_loop::tick::send_refreshes(&backend, &mut memory);
        if once {
            industry_loop::tick::wait_refreshes(&mut memory).await;
            for line in industry_loop::tick::land_refreshes(current, &mut memory) {
                log(&line);
            }
        }
        // After the refreshes are sent, so a slow history read delays no
        // limit and no refresh ask.
        for line in industry_loop::tick::raise_events(&backend, &mut memory, t, &events).await {
            log(&line);
        }
        // After the turn, so a slow container never holds a limit back.
        let mut verdicts =
            match industry_loop::liveness_gather(&industry::WorkshopProbe(&backend), current).await
            {
                Some(reading) => industry_loop::verdicts(&reading, &mut live.restarts, t),
                None => Vec::new(),
            };
        // The settings pull keeps a commit the check refused out of the
        // checkout these settings are read from. Here it is only seen that
        // it does: what the refusal says is for the host's owner.
        let refused = !matches!(industry_host::pull_refused(&pull_state(state)), Ok(None));
        verdicts.extend(industry_loop::pull_verdict(&live, refused));
        for line in industry_loop::step(&mut live, &verdicts, t) {
            log(&line);
        }
        if let Err(e) = industry_loop::save_liveness(state, &live) {
            log(&format!("{}: {e}", state.display()));
        }
        // Each liveness failure goes on the pages of the factories it
        // affects too, which do not need the workshop to show it.
        let workshop_factories = current
            .workshop
            .as_ref()
            .map(|w| w.factories.clone())
            .unwrap_or_default();
        let all_factories: Vec<String> = current.factories.keys().cloned().collect();
        let live_alerts =
            industry_loop::factory_alerts(&live, &workshop_factories, &all_factories, |name| {
                current.factories.get(name).map(|f| {
                    industry_loop::alerts::Links {
                        repo: &f.repo,
                        domain: f.domain.as_deref(),
                    }
                    .page()
                })
            });
        for line in industry_loop::alerts::write_all(&backend, &mut memory, &live_alerts).await {
            log(&line);
        }
        if let Err(e) = industry_loop::save(state, &memory.saved) {
            log(&format!("{}: {e}", state.display()));
        }
        let mut snapshot = industry_loop::status::snapshot(current, &memory, t);
        // Holds are machine notes: the loop reads them in the project the
        // settings name, as the factory commands do. The loop's other
        // machine reads ask no project yet.
        let holds = provision::create::OnProject::new(match &current.backend {
            Backend::Incus { project, .. } => project.clone(),
        });
        snapshot.set_holds(|name| {
            provision::hold_read(&holds, name).unwrap_or_else(|e| {
                log(&e);
                None
            })
        });
        if let Some(archive) = &current.archive {
            snapshot.set_analytics(|name| {
                provision::read_note(&archive.dir, name, u64::try_from(t).unwrap_or(0))
            });
        }
        snapshot.events = recent.envelopes();
        snapshot.liveness = industry_loop::parts(&live, &verdicts);
        snapshot.alerts.clone_from(&live.alerts);
        snapshot.lines =
            industry_loop::line_gather(&industry::WorkshopProbe(&backend), current).await;
        if let Some(d) = &mut snapshot.disk {
            d.host = std::fs::read_to_string("/proc/sys/kernel/hostname")
                .ok()
                .map(|h| h.trim().to_owned())
                .filter(|h| !h.is_empty());
        }
        if let Err(e) = industry_loop::save_status(state, &snapshot) {
            log(&format!("{}: {e}", state.display()));
        }
        if once {
            return ExitCode::SUCCESS;
        }
    }
}

#[cfg(test)]
mod annex_example;

/// Every command that loads the settings, run as root runs it: the host
/// in a folder of the test's, whose owner stands in for root, so the
/// settings are loaded as root loads them ([`provision::layout::load_settings`]).
/// The checkout holds its factories as a link to a folder outside it,
/// which root must not read: each command stops with 78 and the link's
/// path before anything else. A command that loaded the checkout itself
/// would find no industry.toml there and say so instead.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::annex_example::annex_settings;
    use std::cell::RefCell;

    thread_local! {
        static HOST: RefCell<Option<provision::layout::Layout>> = const { RefCell::new(None) };
        static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// A disable tells the factories it changed from those named that had the
    /// plugin off already, each once.
    #[test]
    fn a_disable_names_the_factories_that_had_the_plugin_off() {
        let names = |of: &[&str]| -> Vec<String> { of.iter().map(|f| (*f).to_owned()).collect() };
        let off = names(&["acme-web"]);
        assert_eq!(
            off_for("memo", &off, &[]),
            ["plugin memo: off for acme-web"]
        );
        assert_eq!(
            off_for("memo", &off, &off),
            ["plugin memo: off for acme-web"]
        );
        assert_eq!(
            off_for(
                "memo",
                &off,
                &names(&["shop", "acme-web", "acme-api", "shop"])
            ),
            [
                "plugin memo: off for acme-web",
                "off already for acme-api, shop"
            ]
        );
    }

    /// With the fleet word a push writes the plugins, and only a push: an
    /// upgrade at the factory's tag makes none, so a drain, a create and an
    /// undrain are named, for each factory. Without it no step is.
    #[test]
    fn a_disable_names_the_push_that_takes_the_plugin_off() {
        let off = ["acme-api", "acme-web"].map(str::to_owned);
        assert_eq!(
            after_a_disable(&off, &[factory_api::PLUGIN_FLEET]),
            ["acme-api", "acme-web"].map(|f| format!(
                "it stays on until {f} is pushed again: once that is merged and the host has pulled it, `sudo industry factory drain {f}`, `sudo industry factory create {f}`, then `sudo industry factory undrain {f}`; a create that refuses the tag names the way"
            ))
        );
        assert_eq!(
            after_a_disable(&off, &["adapter-upstream"]),
            [
                "this release of industry gives no factory a plugin yet, so there is nothing to do on one"
            ]
        );
        assert_eq!(
            after_a_change(&off, &[factory_api::PLUGIN_FLEET]),
            ["acme-api", "acme-web"].map(|f| format!(
                "what runs on {f} stays as it is until {f} is pushed again: {}",
                push_again(f)
            ))
        );
        assert_eq!(
            after_a_change(&off, &["adapter-upstream"]),
            [
                "this release of industry gives no factory a plugin yet, so this has no effect on one"
            ]
        );
    }

    /// What happens once, at the so many-th time from then on that a command asks
    /// for the host.
    type Later = (usize, Box<dyn FnOnce()>);

    thread_local! {
        static LATER: RefCell<Option<Later>> = const { RefCell::new(None) };
    }

    pub(super) fn host() -> Option<provision::layout::Layout> {
        let now = LATER.with(|later| {
            let mut later = later.borrow_mut();
            if let Some((left, _)) = later.as_mut() {
                *left -= 1;
            }
            later.take_if(|(left, _)| *left == 0)
        });
        if let Some((_, does)) = now {
            does();
        }
        HOST.with(|h| h.borrow().clone())
    }

    pub(super) fn said(line: &str) {
        SAID.with(|s| s.borrow_mut().push(line.to_owned()));
    }

    /// A host with no machine at all, whose machine port is the fake's,
    /// so `annex apply`'s tests never reach a host's own machines (#2528).
    /// A host command is refused.
    #[derive(Default)]
    struct NoMachines(provision::FakeMachines);

    impl provision::create::Runner for NoMachines {
        fn machines(&self) -> impl provision::Machines + '_ {
            &self.0
        }

        fn machine_host(&self) -> impl provision::MachineHost + '_ {
            &self.0
        }

        fn ask(&self, program: &str, _: &[String]) -> std::io::Result<provision::Output> {
            Err(std::io::Error::other(format!("{program}: no host here")))
        }

        fn run(&self, program: &str, _: &[String]) -> std::io::Result<provision::Output> {
            Err(std::io::Error::other(format!("{program}: no host here")))
        }
    }

    /// `annex apply` of `names` on a host with no machine, which it only
    /// asks for the workshop's container.
    fn annex_apply_here(names: &[&str], repo: &Path, secrets: &Path) -> ExitCode {
        let host = NoMachines::default();
        let code = annex_apply(&host, names, repo, secrets);
        let calls = host.0.calls();
        assert!(
            calls.iter().all(|c| matches!(c, provision::Call::State(_))),
            "{calls:?}"
        );
        code
    }

    /// `run` given the checkout and a folder for the rest, on the host as
    /// root sees it; it must stop with 78 on the link.
    fn refused(run: impl FnOnce(&Path, &Path) -> ExitCode) {
        let root = testing::TestDir::new("industry-root-load");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        std::fs::create_dir_all(&repo).unwrap();
        let outside = root.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("factories")).unwrap();
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        SAID.with(|s| s.borrow_mut().clear());
        let code = run(&repo, &other);
        HOST.with(|h| *h.borrow_mut() = None);
        let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", ExitCode::from(EX_CONFIG)),
            "{said:#?}"
        );
        assert!(
            said.iter()
                .any(|l| l.contains("factories is a symbolic link")),
            "{said:#?}"
        );
    }

    fn block_on<F: std::future::Future<Output = ExitCode>>(f: F) -> ExitCode {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }

    fn no_flags() -> Flags<'static> {
        Flags {
            delete_disk: false,
            no_drain: false,
            tag: None,
            reason: None,
            project: None,
        }
    }

    #[test]
    fn obeya_create_loads_the_settings_as_root() {
        refused(|repo, other| annex_apply_here(&[settings::view::annex::NAME], repo, other));
    }

    /// `annex apply` of `names` with an annex of its own in the settings:
    /// the exit code, what it said, whether Obeya's kept set still stands,
    /// and how often the host was asked for anything.
    fn apply_with_a_sample(names: &[&str], entry: &str) -> (ExitCode, Vec<String>, bool, usize) {
        let root = testing::TestDir::new("industry-apply-two");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &[]);
        let toml = repo.join(settings::INDUSTRY_FILE);
        let text = std::fs::read_to_string(&toml).unwrap();
        std::fs::write(&toml, format!("{text}{entry}")).unwrap();
        keep(&l, &["room"]);
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        SAID.with(|s| s.borrow_mut().clear());
        let host = NoMachines::default();
        let code = annex_apply(&host, names, &repo, &other);
        HOST.with(|h| *h.borrow_mut() = None);
        let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
        (code, said, l_kept_set(&root).exists(), host.0.calls().len())
    }

    const SAMPLE: &str = "\n[annex.sample]\nrepo = \"acme/sample-annex\"\n\
                          program = \"tehas-sample\"\nurl = \"https://sample.acme.test\"\n";

    /// An annex the settings register and industry cannot run yet is refused
    /// in plain words, by its name and with no name, before the first annex
    /// of the run is touched: Obeya's kept set stands and the host was asked
    /// for nothing (#3223).
    #[test]
    fn annex_apply_refuses_what_it_cannot_run_before_it_touches_the_first() {
        for names in [&["sample"][..], &[][..]] {
            let (code, said, kept, asked) = apply_with_a_sample(names, SAMPLE);
            assert_eq!(
                format!("{code:?}"),
                format!("{:?}", ExitCode::from(EX_CONFIG)),
                "{said:#?}"
            );
            let mut want = vec![
                "industry.toml: [annex.sample] is registered, but this industry runs no annex \
                 but obeya yet (tehas-app/tehas-industry#3182); take the entry out",
            ];
            if names.is_empty() {
                want.push(
                    "nothing was applied; industry annex apply obeya still works by its name",
                );
            }
            assert_eq!(said, want, "{names:?}");
            assert!(kept, "{names:?}: the run touched Obeya's kept set");
            assert_eq!(asked, 0, "{names:?}: the run asked the host");
        }
    }

    /// A name no entry registers is refused with the names the settings'
    /// registry holds, and touches nothing.
    #[test]
    fn annex_apply_refuses_an_unknown_name_with_the_settings_registry() {
        let (code, said, kept, asked) = apply_with_a_sample(&["other"], SAMPLE);
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", ExitCode::from(EX_CONFIG))
        );
        assert_eq!(
            said,
            ["annex other is not an annex industry knows; the registry holds obeya, sample"]
        );
        assert!(kept, "the run touched Obeya's kept set");
        assert_eq!(asked, 0, "the run asked the host");
    }

    /// Obeya by its name goes on as before, whatever else the settings
    /// register: its kept set goes first, and the host is asked.
    #[test]
    fn annex_apply_of_obeya_does_not_wait_on_another_annex() {
        let name = settings::view::annex::NAME;
        let (_, said, kept, asked) = apply_with_a_sample(&[name], SAMPLE);
        assert!(!kept, "{said:#?}");
        assert!(asked > 0, "{said:#?}");
        assert!(!said.iter().any(|l| l.contains("sample")), "{said:#?}");
    }

    /// A run the settings load refuses keeps no kept set: the clear of
    /// the kept sets of every annex of the run comes before that load
    /// (#2527 A2).
    #[test]
    fn annex_apply_load_refusal_keeps_no_kept_set() {
        let root = testing::TestDir::new("industry-load-keeps");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        std::fs::create_dir_all(&repo).unwrap();
        let outside = root.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("factories")).unwrap();
        let old = l.annex_releases(settings::view::annex::NAME).join("v1.0.0");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("vouched.json"), "{}").unwrap();
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        let code = annex_apply_here(&[settings::view::annex::NAME], &repo, &other);
        HOST.with(|h| *h.borrow_mut() = None);
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", ExitCode::from(EX_CONFIG))
        );
        assert!(
            !old.join("vouched.json").exists(),
            "the run was refused (78) and the old tag's vouched.json still stands"
        );
    }

    /// The annex's view copy goes out of the workshop's container before the
    /// settings load, so a run refused after that leaves no copy of a release it
    /// did not vouch for served. Where the container does not say whether it is
    /// there the run stops with 1 and its reason, and loads nothing (#2528).
    #[test]
    fn annex_apply_clears_the_view_copy_first() {
        let name = settings::view::annex::NAME;
        for names in [&[name][..], &[]] {
            let root = testing::TestDir::new("industry-clear-first");
            let l = provision::layout::Layout::under(&root);
            keep(&l, &["room"]);
            HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
            SAID.with(|s| s.borrow_mut().clear());
            let host = NoMachines::default();
            let said = provision::Said::new("no answer");
            let fault = provision::Fault::Refused(provision::Refusal::Invalid, said);
            host.0
                .fail(provision::Op::State, provision::Times::Always, fault);
            let code = annex_apply(&host, names, &l.settings(), &root);
            HOST.with(|h| *h.borrow_mut() = None);
            let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
            let failed = format!("{:?}", ExitCode::from(EX_FAILED));
            assert_eq!(format!("{code:?}"), failed, "{said:#?}");
            assert_eq!(said.len(), 1, "{said:#?}");
            let why = "obeya: stopped: cannot tell whether the workshop's container is there, \
                       so Obeya's view copy may still be in it: ";
            assert!(said[0].starts_with(why), "{said:#?}");
            assert!(
                !l_kept_set(&root).exists(),
                "{names:?}: the kept set stands"
            );
            let workshop = provision::Target::Service(provision::Service::Workshop);
            assert_eq!(
                host.0.calls(),
                [provision::Call::State(workshop)],
                "{names:?}"
            );
        }
    }

    /// The shape of the pre-clear loop: it goes over every annex of the
    /// run and refuses the run only after the walk, so an annex whose
    /// clear refuses leaves the sets of the annexes after it gone all the
    /// same (#2527 A2). The registry holds one annex today, so a run
    /// cannot hold two of its own: this lists the one entry twice, and
    /// makes the releases folder a link, which refuses every clear. The
    /// loop's shape then shows itself in the refusals it logs: one per
    /// entry of the run, not one and an early return.
    #[test]
    fn a_refused_clear_still_walks_every_annex_of_the_run() {
        let root = testing::TestDir::new("industry-clear-walk");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        std::fs::create_dir_all(&repo).unwrap();
        let at = l.annex_releases(settings::view::annex::NAME);
        let target = root.join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &at).unwrap();
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        SAID.with(|s| s.borrow_mut().clear());
        let name = settings::view::annex::NAME;
        let code = annex_apply_here(&[name, name], &repo, &other);
        HOST.with(|h| *h.borrow_mut() = None);
        let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", ExitCode::from(EX_FAILED)),
            "{said:#?}"
        );
        let stopped = said.iter().filter(|line| line.contains("stopped:")).count();
        assert_eq!(
            stopped, 2,
            "the loop refused the run on the first annex and never walked the rest: {said:#?}"
        );
    }

    #[test]
    fn workshop_create_loads_the_settings_as_root() {
        refused(|repo, other| {
            workshop_create(&NoMachines::default(), repo, other, other, Turn::Now, false)
        });
    }

    /// What is done beside a run, once, when that run reads its keys.
    type Beside = Box<dyn FnOnce(&Keystore)>;

    /// A host that keeps industry's secrets, layer by layer, and whose
    /// `systemd-creds` reads and writes them there.
    #[derive(Default)]
    struct Keystore {
        machines: provision::FakeMachines,
        layers: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, String>>>,
        beside: RefCell<Option<Beside>>,
        reads: std::cell::Cell<usize>,
    }

    impl Keystore {
        fn named(at: &str) -> String {
            at.rsplit('/').next().unwrap().to_owned()
        }
    }

    impl provision::create::Runner for Keystore {
        fn machines(&self) -> impl provision::Machines + '_ {
            &self.machines
        }

        fn machine_host(&self) -> impl provision::MachineHost + '_ {
            &self.machines
        }

        fn ask(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
            let said = |status: i32, text: &str| provision::Output {
                status: Some(status),
                stdout: text.as_bytes().to_vec(),
                stderr: String::new(),
                stderr_bytes: 0,
            };
            let layer = |at: &str| {
                let layers = self.layers.lock().unwrap();
                layers.get(&Keystore::named(at)).cloned()
            };
            match (program, args) {
                ("test", [_, at]) => Ok(said(i32::from(layer(at).is_none()), "")),
                ("systemd-creds", [verb, at, _]) if verb == "decrypt" => {
                    if let Some(beside) = self.beside.take() {
                        beside(self);
                    }
                    self.reads.set(self.reads.get() + 1);
                    Ok(said(0, &layer(at).unwrap()))
                }
                ("mv", [.., from, to]) => {
                    let mut layers = self.layers.lock().unwrap();
                    let text = layers.remove(&Keystore::named(from)).unwrap();
                    layers.insert(Keystore::named(to), text);
                    Ok(said(0, ""))
                }
                ("getent", [_, user]) if user == provision::layout::GATE_USER => Ok(said(
                    0,
                    "industry-gate:x:997:997::/var/lib/industry-gate:/bin/sh\n",
                )),
                ("id", [_, user]) => Ok(said(0, user)),
                (_, [.., get_url, _]) if get_url == "get-url" => {
                    Ok(said(0, "git@github.com:acme/settings.git\n"))
                }
                _ => Ok(said(0, "")),
            }
        }

        fn run(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
            self.ask(program, args)
        }

        fn input(
            &self,
            program: &str,
            args: &[String],
            stdin: &[u8],
        ) -> std::io::Result<provision::Output> {
            assert_eq!((program, args[0].as_str()), ("systemd-creds", "encrypt"));
            let text = String::from_utf8(stdin.to_vec()).unwrap();
            let layer = Keystore::named(&args[3]);
            self.layers.lock().unwrap().insert(layer, text);
            self.ask("", &[])
        }
    }

    /// The two commands that give industry's keys to a container: the secret
    /// taken back in these tests, and a run by its host's own secrets, or in its
    /// turn, whose unit was given its credentials before. How it ends, and what
    /// it says.
    fn keyed_runs() -> [(&'static str, &'static str); 2] {
        [
            ("workshop create", "INDUSTRY_MCP_KEY_ACME_WEB"),
            ("annex apply", settings::view::annex::ANNEX_OBEYA_KEY),
        ]
    }

    /// Runs `command` as `main` does, with the keys of its unit and those of
    /// the host as `layers` were at its start.
    fn keyed_run(
        command: &str,
        host: &Keystore,
        layers: &std::collections::BTreeMap<String, String>,
        turn: Turn,
        l: &provision::layout::Layout,
    ) -> (ExitCode, Vec<String>) {
        let create =
            |repo: &Path, unit: &Path| workshop_create(host, repo, unit, &l.skills(), turn, false);
        HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
        SAID.with(|s| s.borrow_mut().clear());
        let unit = credentials_folder().unwrap();
        std::fs::create_dir_all(&unit).unwrap();
        for (layer, text) in layers {
            let at = unit.join(layer);
            let _ = std::fs::remove_file(&at);
            std::fs::write(&at, text).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o400);
            std::fs::set_permissions(&at, mode).unwrap();
        }
        let repo = l.settings();
        let code = match command {
            "workshop create" => create(&repo, &unit),
            _ => annex_apply(host, &[settings::view::annex::NAME], &repo, &unit),
        };
        HOST.with(|h| *h.borrow_mut() = None);
        (code, SAID.with(|s| std::mem::take(&mut *s.borrow_mut())))
    }

    /// A host that `init` set up, with the settings of an annex and every key
    /// they ask for, in the shared layer but for `own`, which is in millwright's.
    fn keyed_host(root: &Path, own: &str) -> (provision::layout::Layout, Keystore) {
        let l = provision::layout::Layout::under(root);
        annex_settings(l.settings(), &[]);
        let key = l.settings().join("obeya-minisign.pub");
        std::fs::write(key, industry_host::PUBLIC_KEY).unwrap();
        let answers = provision::layout::Answers {
            settings_url: "https://git.example.org/acme/settings".to_owned(),
            settings_dir: None,
            names: None,
        };
        provision::layout::save(&l, &answers).unwrap();
        let key = "k".repeat(40);
        let names = [
            settings::ADAPTER_APP_KEY,
            settings::ADAPTER_CLIENT_ID,
            "INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
            "INDUSTRY_MCP_KEY_ACME_WEB",
            settings::view::annex::ANNEX_OBEYA_KEY,
        ];
        let text = |of: &dyn Fn(&str) -> bool| -> String {
            let these = names.iter().filter(|n| of(n));
            these.map(|n| format!("{n}={key}\n")).collect()
        };
        let host = Keystore::default();
        host.layers.lock().unwrap().extend([
            ("industry.env".to_owned(), text(&|n| n != own)),
            ("millwright.env".to_owned(), text(&|n| n == own)),
        ]);
        (l, host)
    }

    fn is_missing(said: &[String], name: &str) -> bool {
        let missing = format!("{name} is not in industry's secrets");
        said.iter().any(|l| l.contains(&missing))
    }

    /// A key taken back after the unit of a run got its credentials, and before
    /// that run has the container: the run goes by what the host's secrets hold
    /// then, in whichever of the two layers the key was. So does one that waits
    /// for its turn meanwhile.
    #[test]
    fn a_run_goes_by_the_keys_of_when_it_has_the_container() {
        for (command, name) in keyed_runs() {
            for own in ["", name] {
                let root = testing::TestDir::new("industry-keys-now");
                let (l, host) = keyed_host(&root, own);
                let given = host.layers.lock().unwrap().clone();
                let (_, said) = keyed_run(command, &host, &given, Turn::Now, &l);
                assert!(!is_missing(&said, name), "{command}: {said:#?}");

                let factory = (!own.is_empty()).then_some("millwright");
                let quiet = &mut |_: &str| {};
                industry_host::creds::unset(&host, &l, None, factory, &[name], quiet).unwrap();
                let (code, said) = keyed_run(command, &host, &given, Turn::Now, &l);
                let refused = format!("{:?}", ExitCode::from(EX_CONFIG));
                assert_eq!(format!("{code:?}"), refused, "{command}: {said:#?}");
                assert!(is_missing(&said, name), "{command} {own}: {said:#?}");
            }
        }

        // The same while the run waits. So are the settings of then.
        let name = "INDUSTRY_MCP_KEY_ACME_WEB";
        let root = testing::TestDir::new("industry-keys-turn");
        let (l, host) = keyed_host(&root, "");
        let given = host.layers.lock().unwrap().clone();
        let first = service_containers::workshop::alone(&l, "secrets unset").unwrap();
        let layers = std::sync::Arc::clone(&host.layers);
        let toml = l
            .settings()
            .join(Path::new("industry").with_extension("toml"));
        let unset = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let mut layers = layers.lock().unwrap();
            let shared = layers.get_mut("industry.env").unwrap();
            *shared = shared.replace(name, "INDUSTRY_OTHER");
            drop(first);
        });
        let (_, said) = keyed_run("workshop create", &host, &given, Turn::Waits, &l);
        unset.join().unwrap();
        assert!(said[0].contains("waiting for the run at work"), "{said:#?}");
        assert!(is_missing(&said, name), "{said:#?}");

        let first = service_containers::workshop::alone(&l, "annex apply").unwrap();
        let merge = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            let text = std::fs::read_to_string(&toml).unwrap();
            std::fs::write(&toml, format!("{text}\n[merged_meanwhile]\n")).unwrap();
            drop(first);
        });
        let (code, said) = keyed_run("workshop create", &host, &given, Turn::Waits, &l);
        merge.join().unwrap();
        let refused = format!("{:?}", ExitCode::from(EX_CONFIG));
        assert_eq!(format!("{code:?}"), refused, "{said:#?}");
        let named = said.iter().any(|l| l.contains("merged_meanwhile"));
        assert!(named, "{said:#?}");
    }

    /// The gate's key is made anew where that was asked for, and in no other
    /// run, whether it waits for its turn or not: such a run goes by the key that
    /// stands on the host, and stops where that does not read.
    #[test]
    fn only_a_run_that_was_asked_to_makes_a_new_gate_key() {
        let root = testing::TestDir::new("industry-gate-key");
        let (l, host) = keyed_host(&root, "");
        std::fs::create_dir_all(l.bin()).unwrap();
        let interface = service_containers::workshop::PROGRAM;
        for program in service_containers::workshop::PROGRAMS
            .into_iter()
            .chain([interface])
        {
            std::fs::write(l.bin().join(program), "a program").unwrap();
        }
        for skill in service_containers::workshop::skill_names() {
            let skill = l.skills().join(skill);
            std::fs::create_dir_all(&skill).unwrap();
            std::fs::write(skill.join("SKILL.md"), "a skill").unwrap();
        }
        std::fs::create_dir_all(l.host_key().parent().unwrap()).unwrap();
        let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHostKeyOfTheIndustryHost root@host\n";
        std::fs::write(l.host_key(), key).unwrap();
        // Neither file reads. A run that keeps the key stops at the first, and
        // one that makes it anew at the second, which it reads next.
        let [gate, own] = [l.gate_home(), l.home()].map(|h| h.join(".ssh/authorized_keys"));
        for keys in [&gate, &own] {
            std::fs::create_dir_all(keys).unwrap();
        }
        HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
        let secrets = root.join("secrets");
        std::fs::create_dir_all(&secrets).unwrap();
        for (layer, text) in host.layers.lock().unwrap().iter() {
            std::fs::write(secrets.join(layer), text).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o400);
            std::fs::set_permissions(secrets.join(layer), mode).unwrap();
        }
        for turn in [Turn::Now, Turn::Waits] {
            for (new_gate_key, stops_at) in [(false, &gate), (true, &own)] {
                SAID.with(|s| s.borrow_mut().clear());
                let code = workshop_create(
                    &host,
                    &l.settings(),
                    &secrets,
                    &l.skills(),
                    turn,
                    new_gate_key,
                );
                let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
                let failed = format!("{:?}", ExitCode::from(EX_FAILED));
                assert_eq!(format!("{code:?}"), failed, "{said:#?}");
                let stops = format!("workshop: stopped: {}: ", stops_at.display());
                assert!(
                    said.last().is_some_and(|l| l.starts_with(&stops)),
                    "{turn:?}, {new_gate_key}: {said:#?}"
                );
            }
        }
        HOST.with(|h| *h.borrow_mut() = None);
    }

    /// `annex apply` goes by the annexes of when it has the container: one that
    /// came into the settings right before is one of them, and refused here as
    /// this release does not run it, with nothing asked of any container.
    #[test]
    fn annex_apply_goes_by_the_annexes_of_when_it_has_the_container() {
        let root = testing::TestDir::new("industry-annexes-now");
        let l = provision::layout::Layout::under(&root);
        annex_settings(l.settings(), &[]);
        let toml = l
            .settings()
            .join(Path::new("industry").with_extension("toml"));
        // The annexes are asked for with the host, and then the host is again.
        let merge = move || {
            let text = std::fs::read_to_string(&toml).unwrap();
            std::fs::write(&toml, format!("{text}{SAMPLE}")).unwrap();
        };
        LATER.with(|at| *at.borrow_mut() = Some((2, Box::new(merge))));
        HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
        SAID.with(|s| s.borrow_mut().clear());
        let host = NoMachines::default();
        let code = annex_apply(&host, &[], &l.settings(), &root);
        HOST.with(|h| *h.borrow_mut() = None);
        let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert!(LATER.with(|at| at.borrow().is_none()), "{said:#?}");
        let refused = format!("{:?}", ExitCode::from(EX_CONFIG));
        assert_eq!(format!("{code:?}"), refused, "{said:#?}");
        assert_eq!(host.0.calls().len(), 0, "{said:#?}");
        let sample = "[annex.sample] is registered";
        assert!(said.iter().any(|l| l.contains(sample)), "{said:#?}");
    }

    /// Nobody takes a key back from the time a run reads it to that run's end:
    /// the unset is refused, names the run, leaves the secrets as they are, and
    /// says that the key is good until it has gone through. A second run is
    /// refused too.
    #[test]
    fn nothing_changes_the_container_while_a_run_has_it() {
        for (command, name) in keyed_runs() {
            for factory in [None, Some("millwright")] {
                let root = testing::TestDir::new("industry-keys-held");
                let (l, host) = keyed_host(&root, factory.map_or("", |_| name));
                let given = host.layers.lock().unwrap().clone();
                let here = l.clone();
                host.beside.replace(Some(Box::new(move |host| {
                    let before = host.layers.lock().unwrap().clone();
                    let quiet = &mut |_: &str| {};
                    let names = &[name];
                    let done =
                        industry_host::creds::unset(host, &here, None, factory, names, quiet);
                    let why = done.unwrap_err();
                    let holder = format!("industry {command}, process {}.", std::process::id());
                    assert!(why.contains(&holder), "{why}");
                    assert!(why.contains("is good at the gateway"), "{why}");
                    assert!(!why.contains("no copy"), "{why}");
                    let line =
                        industry_host::creds::unset_line(host, &here, None, factory, 1, quiet);
                    assert!(line.unwrap_err().contains(&holder));
                    assert_eq!(*host.layers.lock().unwrap(), before);
                    // Its own layer is no concern of the workshop's.
                    let own = Some("acme-web");
                    let done = industry_host::creds::unset(host, &here, None, own, names, quiet);
                    assert_eq!(
                        done.unwrap_err(),
                        format!("{name} is not set in acme-web.env")
                    );
                })));
                let (_, said) = keyed_run(command, &host, &given, Turn::Now, &l);
                assert!(host.beside.borrow().is_none(), "it read no key: {said:#?}");
                let after = service_containers::workshop::alone(&l, "secrets unset");
                assert!(after.is_ok(), "{command} keeps it after its end");
            }
            // The run that comes second.
            let root = testing::TestDir::new("industry-keys-second");
            let (l, host) = keyed_host(&root, "");
            let given = host.layers.lock().unwrap().clone();
            let first = service_containers::workshop::alone(&l, "upgrade").unwrap();
            let (code, said) = keyed_run(command, &host, &given, Turn::Now, &l);
            drop(first);
            let failed = format!("{:?}", ExitCode::from(EX_FAILED));
            assert_eq!(format!("{code:?}"), failed, "{said:#?}");
            assert!(said[0].contains("industry upgrade, process "), "{said:#?}");
            assert_eq!(said.len(), 1, "{said:#?}");
            assert_eq!((host.machines.calls().len(), host.reads.get()), (0, 0));
        }
    }

    /// Where no `init` set the host up, or the secrets are in a folder of a
    /// person's, that folder is read, and nothing of the host's.
    #[test]
    fn a_folder_of_secrets_is_read_as_it_is() {
        let name = "INDUSTRY_MCP_KEY_ACME_WEB";
        let root = testing::TestDir::new("industry-keys-folder");
        let (l, host) = keyed_host(&root, "");
        let folder = root.join("mine");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("industry.env"), format!("{name}=mine\n")).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o600);
        std::fs::set_permissions(folder.join("industry.env"), mode).unwrap();
        let read = |credentials: Option<&Path>| {
            let repo = l.settings();
            industry_host::creds::keys_now(&host, &l, &repo, &folder, credentials).unwrap()
        };
        for credentials in [None, Some(root.join("credentials"))] {
            assert!(read(credentials.as_deref()).contains("=mine"));
        }
        assert!(!read(Some(&folder)).contains("=mine"), "the unit's own");
        std::fs::remove_file(l.answers()).unwrap();
        assert!(read(Some(&folder)).contains("=mine"), "no init here");
    }

    #[test]
    fn factory_create_loads_the_settings_as_root() {
        refused(|repo, other| {
            block_on(factory(
                Op::Create,
                "a",
                repo,
                Some(other),
                None,
                no_flags(),
            ))
        });
    }

    /// Whether this is the child in which `test`, of this module, is to run: one that finds
    /// none of the host's programs, so that with a broken lock too no machine of the host is
    /// asked. Else the child is run here, and has to pass.
    fn is_without_programs(test: &str) -> bool {
        const CHILD: &str = "WITHOUT_PROGRAMS";
        if let Some(ran) = std::env::var_os(CHILD) {
            std::fs::write(ran, "").unwrap();
            return true;
        }
        let root = testing::TestDir::new("industry-no-programs");
        let ran = root.join("ran");
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("tests::{test}"), "--nocapture"])
            .env(CHILD, &ran)
            .env("PATH", root.join("no-programs"))
            .status()
            .unwrap();
        assert!(ended.success(), "{test}: {ended}");
        assert!(ran.exists(), "{test} is no test of this module");
        false
    }

    /// A second create or upgrade of a factory does not start while one
    /// runs, and says so (tehas-app/tehas-industry#3322).
    #[test]
    fn a_second_create_or_upgrade_of_a_factory_says_that_one_runs() {
        if !is_without_programs("a_second_create_or_upgrade_of_a_factory_says_that_one_runs") {
            return;
        }
        let root = testing::TestDir::new("industry-change-lock");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &[]);
        let held = lifecycle::change_lock(&l, "acme-web").unwrap();
        assert!(held.is_some());
        let unit = "industry-factory-create-acme-web-7.service";
        for (op, unit, at) in [
            (Op::Create, unit, format!("runs in {unit}: ")),
            (Op::Upgrade, unit, format!("runs in {unit}: ")),
            (Op::Upgrade, "", "runs, its unit not known (".to_owned()),
        ] {
            std::fs::write(l.factory_lock("acme-web"), unit).unwrap();
            HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
            SAID.with(|s| s.borrow_mut().clear());
            let code = block_on(factory(op, "acme-web", &repo, None, None, no_flags()));
            HOST.with(|h| *h.borrow_mut() = None);
            let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
            assert_eq!(
                format!("{code:?}"),
                format!("{:?}", ExitCode::from(EX_BUSY)),
                "{said:#?}"
            );
            assert!(
                said.iter()
                    .any(|l| l.contains(&at) && l.contains("changed nothing")),
                "{said:#?}"
            );
        }
    }

    /// A person's drain and undrain, on the host and from the chat, change
    /// nothing while a create or an upgrade has the factory: they say what
    /// runs and exit 75. This test runs itself as each command, with none of
    /// the host's programs to be found.
    #[test]
    fn a_drain_or_undrain_beside_an_upgrade_changes_nothing_and_says_so() {
        const AT: &str = "DRAIN_AT";
        if let Some(at) = std::env::var_os(AT) {
            let l = provision::layout::Layout::under(Path::new(&at));
            HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
            let repo = l.settings();
            let asked = std::env::var("SSH_ORIGINAL_COMMAND").unwrap_or_default();
            let code = match asked.as_str() {
                "" => match std::env::var("DRAIN_OP").as_deref() {
                    Ok("drain") => block_on(factory(
                        Op::Drain,
                        "acme-web",
                        &repo,
                        None,
                        None,
                        no_flags(),
                    )),
                    _ => block_on(factory(
                        Op::Undrain,
                        "acme-web",
                        &repo,
                        None,
                        None,
                        no_flags(),
                    )),
                },
                _ => block_on(gate(&repo, None)),
            };
            SAID.with(|s| s.borrow().iter().for_each(|l| eprintln!("said {l}")));
            eprintln!("code {code:?}");
            return;
        }
        let root = testing::TestDir::new("industry-drain-lock");
        let l = provision::layout::Layout::under(&root);
        annex_settings(l.settings(), &[]);
        // What each says once it has asked the machine, which nothing answers.
        let asked = |said: &str| {
            [
                "tehas limit: ",
                "the upgrade's mark on acme-web did not read",
            ]
            .iter()
            .any(|first| said.contains(first))
        };
        let me = std::env::current_exe().unwrap();
        let this = "tests::a_drain_or_undrain_beside_an_upgrade_changes_nothing_and_says_so";
        let run = |gate: bool, op: &str| {
            let mut cmd = std::process::Command::new(&me);
            cmd.args(["--exact", this, "--nocapture", "--test-threads=1"])
                .env(AT, root.path())
                .env("PATH", root.join("no-programs"))
                .env("DRAIN_OP", op)
                .env_remove("SSH_ORIGINAL_COMMAND");
            if gate {
                cmd.env("SSH_ORIGINAL_COMMAND", format!("factory {op} acme-web"));
            }
            let out = cmd.output().unwrap();
            String::from_utf8_lossy(&out.stderr).into_owned()
        };
        let unit = "industry-factory-upgrade-acme-web-7.service";
        let code = |code: u8| format!("code {:?}", ExitCode::from(code));
        for gate in [false, true] {
            for op in ["drain", "undrain"] {
                let at = format!("{op}, gate {gate}");
                let held = lifecycle::change_lock(&l, "acme-web").unwrap();
                std::fs::write(l.factory_lock("acme-web"), unit).unwrap();
                let said = run(gate, op);
                assert!(said.contains(&code(EX_BUSY)), "{at}: {said}");
                let why = format!(
                    "a create or upgrade of it runs in {unit}, and nothing else changes the \
                     factory's drain beside it: this one changed nothing. Run it again once that \
                     has ended"
                );
                assert!(said.contains(&why), "{at}: {said}");
                assert!(!asked(&said), "{at}: the machine was asked: {said}");
                // Once that process is gone the way is open.
                drop(held);
                let said = run(gate, op);
                assert!(said.contains(&code(EX_FAILED)), "{at}: {said}");
                assert!(!said.contains(unit), "{at}: {said}");
                assert!(asked(&said), "{at}: {said}");
            }
        }
    }

    /// A create or an upgrade that meets a drain in its first moments says so.
    #[test]
    fn an_upgrade_beside_a_drain_that_begins_is_told_of_the_drain() {
        if !is_without_programs("an_upgrade_beside_a_drain_that_begins_is_told_of_the_drain") {
            return;
        }
        let root = testing::TestDir::new("industry-drain-first");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &[]);
        let _held = lifecycle::drain_lock(&l, "acme-web").unwrap();
        for op in [Op::Create, Op::Upgrade, Op::Drain, Op::Undrain] {
            HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
            SAID.with(|s| s.borrow_mut().clear());
            let code = block_on(factory(op, "acme-web", &repo, None, None, no_flags()));
            HOST.with(|h| *h.borrow_mut() = None);
            let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
            let busy = ExitCode::from(EX_BUSY);
            assert_eq!(format!("{code:?}"), format!("{busy:?}"), "{said:#?}");
            let why = "acme-web: a drain or undrain of it has just begun: this one changed \
                       nothing. Run it again";
            assert!(said.iter().any(|l| l == why), "{said:#?}");
        }
    }

    #[test]
    fn every_factory_command_loads_the_settings_as_root() {
        for (op, name) in Op::ALL {
            let adopt = matches!(op, Op::Adopt).then_some(("x", false));
            refused(|repo, other| {
                let code = block_on(factory(op, "a", repo, Some(other), adopt, no_flags()));
                eprintln!("factory {name}: {code:?}");
                code
            });
        }
    }

    /// What the settings refuse is refused with 78 before any lock is made.
    #[test]
    fn a_name_the_settings_do_not_have_makes_no_lock() {
        let root = testing::TestDir::new("industry-no-lock");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &[]);
        for op in [Op::Create, Op::Upgrade] {
            for name in ["other", "../x", ""] {
                HOST.with(|h| *h.borrow_mut() = Some(l.clone()));
                SAID.with(|s| s.borrow_mut().clear());
                let code = block_on(factory(op, name, &repo, None, None, no_flags()));
                HOST.with(|h| *h.borrow_mut() = None);
                let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
                let none = format!("no factory {name} in {}/factories", repo.display());
                assert_eq!(said.last(), Some(&none), "{said:#?}");
                let want = ExitCode::from(EX_CONFIG);
                assert_eq!(format!("{code:?}"), format!("{want:?}"));
                assert!(!l.factory_lock("x").parent().unwrap().exists(), "{name:?}");
            }
        }
    }

    #[test]
    fn factory_grow_loads_the_settings_as_root() {
        refused(|repo, _| grow(repo));
    }

    #[test]
    fn disk_guard_loads_the_settings_as_root() {
        refused(disk_guard);
    }

    #[test]
    fn om_intake_loads_the_settings_as_root() {
        refused(|repo, other| block_on(om_intake(repo, other, other)));
    }

    #[test]
    fn millwright_loads_the_settings_as_root() {
        refused(|repo, other| block_on(millwright(repo, other, other)));
    }

    #[test]
    fn usage_reconcile_loads_the_settings_as_root() {
        refused(|repo, other| usage_reconcile(Utc::now(), 1, repo, other));
    }

    #[test]
    fn status_with_a_repo_loads_the_settings_as_root() {
        refused(|repo, other| status(other, None, Some(repo), false));
    }

    #[test]
    fn the_loop_loads_the_settings_as_root() {
        refused(|repo, other| block_on(run_loop(repo, other, None, true)));
    }

    /// The kept set of the pinned tag under `l`, vouching for `plugins`,
    /// each with a digest of its own.
    fn keep(l: &provision::layout::Layout, plugins: &[&str]) {
        let at = l.annex_releases(settings::view::annex::NAME).join("v1.1.0");
        std::fs::create_dir_all(&at).unwrap();
        let plugins: Vec<String> = plugins
            .iter()
            .enumerate()
            .map(|(i, n)| {
                format!(
                    "{{\"name\":\"{n}\",\"repo_id\":\"r\",\"commit\":\"{}\",\"package_sha256\":\"{}\"}}",
                    "0".repeat(40),
                    format!("{:02x}", i + 1).repeat(32)
                )
            })
            .collect();
        std::fs::write(
            at.join("vouched.json"),
            format!(
                "{{\"annex\":\"{}\",\"tag\":\"v1.1.0\",\"annex_release\":\"1.1\",\"key_sha256\":\"{}\",\"plugins\":[{}]}}",
                settings::view::annex::NAME,
                "a".repeat(64),
                plugins.join(",")
            ),
        )
        .unwrap();
    }

    fn digest(i: usize) -> String {
        format!("{:02x}", i + 1).repeat(32)
    }

    /// The status read gives each registered annex the plugins of the kept
    /// set of its pinned release, the digests the set's own and
    /// `delivered` false for all of them until A4 says what the factories
    /// run (#2527 A3). No settings read names no annex.
    #[test]
    fn the_status_reads_the_embedded_plugins_of_the_kept_set() {
        let root = testing::TestDir::new("industry-status-plugins");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &["roomy"]);
        keep(&l, &["room", "board"]);
        HOST.with(|h| *h.borrow_mut() = Some(l));
        let s = provision::layout::load_settings(&super::host(), &repo)
            .unwrap_or_else(|p| panic!("{:?}", p.0))
            .settings;
        let got = annex_plugins(Some(&s));
        HOST.with(|h| *h.borrow_mut() = None);
        assert_eq!(
            got,
            vec![(
                settings::view::annex::NAME.to_owned(),
                Ok(vec![
                    wire::AnnexPlugin {
                        name: "room".to_owned(),
                        digest: digest(0),
                        delivered: false,
                    },
                    wire::AnnexPlugin {
                        name: "board".to_owned(),
                        digest: digest(1),
                        delivered: false,
                    },
                ])
            )]
        );
        assert!(annex_plugins(None).is_empty());
    }

    /// A missing kept set names no plugin: the annex lists none, never a
    /// guess. And an annex that is registered without a pinned release
    /// guards nothing and lists nothing of its own.
    #[test]
    fn no_kept_set_and_no_pin_list_no_plugins() {
        let root = testing::TestDir::new("industry-status-no-set");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &[]);
        HOST.with(|h| *h.borrow_mut() = Some(l));
        let s = provision::layout::load_settings(&super::host(), &repo)
            .unwrap_or_else(|p| panic!("{:?}", p.0))
            .settings;
        assert_eq!(annex_plugins(Some(&s)), vec![]);
        HOST.with(|h| *h.borrow_mut() = None);
    }

    /// A set that is there and does not read says its fault on the
    /// status's own tongue and lists no plugins: the status keeps
    /// printing what the other reads gave (#2527 A3). The view itself
    /// carries the fault beside the annex, in `--json` as
    /// `plugins_fault`, so a reader tells a set that does not read from a
    /// release that embeds nothing, whose `plugins_fault` is null.
    #[test]
    fn a_set_that_does_not_read_is_said_and_lists_none() {
        let root = testing::TestDir::new("industry-status-bad-set");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &[]);
        keep(&l, &["room"]);
        std::fs::write(
            l.annex_releases(settings::view::annex::NAME)
                .join("v1.1.0")
                .join("vouched.json"),
            "{",
        )
        .unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        SAID.with(|s| s.borrow_mut().clear());
        let s = provision::layout::load_settings(&super::host(), &repo)
            .unwrap_or_else(|p| panic!("{:?}", p.0))
            .settings;
        let got = annex_plugins(Some(&s));
        HOST.with(|h| *h.borrow_mut() = None);
        let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert!(
            matches!(&got[..], [(name, Err(e))] if name == settings::view::annex::NAME
                && e.contains("does not read as a vouched set")),
            "{got:?}"
        );
        let view = industry_host::annexes(Some(&s), &[], &got);
        assert!(
            view[0].plugins.is_empty(),
            "plugins were listed off a set that does not read"
        );
        let json = serde_json::to_value(&view[0]).unwrap();
        assert!(
            json["plugins_fault"]
                .as_str()
                .is_some_and(|f| f.contains("does not read as a vouched set")),
            "{json}"
        );
        let none = industry_host::annexes(Some(&s), &[], &[]);
        assert_eq!(
            serde_json::to_value(&none[0]).unwrap()["plugins_fault"],
            serde_json::Value::Null
        );
        assert!(
            said.iter().any(|l| l.contains(settings::view::annex::NAME)
                && l.contains("the kept vouched set does not read")),
            "{said:#?}"
        );
    }

    /// `annex apply` refuses a `[[plugin]]` entry naming a plugin the kept
    /// set of the pinned release embeds: the one sentence, 78 like the
    /// settings refusals, and the kept sets of the run gone all the same
    /// (#2527 A2, A3).
    #[test]
    fn annex_apply_refuses_an_entry_naming_an_embedded_plugin() {
        let root = testing::TestDir::new("industry-apply-refusal");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &["board", "roomy"]);
        keep(&l, &["room", "board"]);
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        SAID.with(|s| s.borrow_mut().clear());
        let code = annex_apply_here(&[settings::view::annex::NAME], &repo, &other);
        HOST.with(|h| *h.borrow_mut() = None);
        let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", ExitCode::from(EX_CONFIG)),
            "{said:#?}"
        );
        assert!(
            said.iter()
                .any(|l| l == "board comes with annex obeya; it has no entry of its own"),
            "{said:#?}"
        );
        assert!(
            !said.iter().any(|l| l.contains("roomy comes with")),
            "an entry naming nothing embedded was refused: {said:#?}"
        );
        assert!(
            !l_kept_set(&root).exists(),
            "the run was refused (78) and a kept set still stands"
        );
    }

    fn l_kept_set(root: &testing::TestDir) -> std::path::PathBuf {
        provision::layout::Layout::under(root)
            .annex_releases(settings::view::annex::NAME)
            .join("v1.1.0")
            .join("vouched.json")
    }

    /// An entry naming nothing the kept set embeds passes the guard: the
    /// run goes on past it, and no refusal sentence is said. Here the run
    /// ends on the tokens it is missing, not on the plugin list.
    #[test]
    fn an_entry_naming_nothing_embedded_passes_the_guard() {
        let root = testing::TestDir::new("industry-apply-passes");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &["roomy"]);
        keep(&l, &["room"]);
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        SAID.with(|s| s.borrow_mut().clear());
        let code = annex_apply_here(&[settings::view::annex::NAME], &repo, &other);
        HOST.with(|h| *h.borrow_mut() = None);
        let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert!(
            !said.iter().any(|l| l.contains("comes with annex")),
            "an entry naming nothing embedded was refused: {said:#?}"
        );
        eprintln!("the run went on past the guard with {code:?}");
    }

    /// The container of an annex the settings no longer have is stopped
    /// before the annexes of the run are applied, so one that fails, here for
    /// want of its tokens, doesn't keep it running (#3224).
    #[test]
    fn an_annex_taken_out_is_stopped_though_another_ones_apply_fails() {
        use provision::{MachineName, MachineState, Machines, Note, Presence, Target};
        let root = testing::TestDir::new("industry-apply-gone");
        let l = provision::layout::Layout::under(&root);
        let repo = l.settings();
        annex_settings(&repo, &["roomy"]);
        std::fs::create_dir_all(l.annex_containers()).unwrap();
        std::fs::write(l.annex_containers().join("sample"), "").unwrap();
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        HOST.with(|h| *h.borrow_mut() = Some(l));
        SAID.with(|s| s.borrow_mut().clear());
        let host = NoMachines::default();
        let sample = Target::of("sample").unwrap();
        host.0.machine(&sample, Presence::Running);
        let name = MachineName::new("sample").unwrap();
        host.0.set_note(&name, Note::Annex, "sample").unwrap();
        let code = annex_apply(&host, &[settings::view::annex::NAME], &repo, &other);
        HOST.with(|h| *h.borrow_mut() = None);
        let said = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert_ne!(format!("{code:?}"), format!("{:?}", ExitCode::SUCCESS));
        assert_eq!(host.0.state(&sample), Ok(Presence::Stopped), "{said:#?}");
    }
}
