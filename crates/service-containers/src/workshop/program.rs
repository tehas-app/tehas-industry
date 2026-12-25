//! The Interface's program in the workshop's container: its user, its unit,
//! and the two sockets by which the workshop leaves it the people's address
//! (tehas-app/tehas-interface#116).
//!
//! All of it is made only where [`SERVED_BY`] says [`ServedBy::Program`]. Else
//! `workshop create` makes none of it and takes away what it finds.

use super::{AGENT_ROOT, AGENT_USER, APPLIED, KEYS, ON, Put, RELAY_HOME, STATE, Stop, USER, exec};
use crate::machine::{self, Built, root, step, unless};
use provision::create::{Runner, Step, run_steps};
use provision::{Machines, STEP_BOUND, Target};

/// Who answers people at `[workshop] listen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServedBy {
    Workshop,
    /// The Interface's program, handed what it needs by [`program_units`].
    Program,
}

/// Who does in this release. No setting and no flag says it otherwise.
pub const SERVED_BY: ServedBy = ServedBy::Workshop;

/// The program, and the user it runs as and the workshop answers.
pub const PROGRAM: &str = "industry-interface";
pub const PROGRAM_USER: &str = "interface";

const PROGRAM_UNIT: &str = "industry-interface.service";
const WORKSHOP_UNIT: &str = "industry-workshop.service";
const UNITS: &str = "/etc/systemd/system";

/// Each file systemd reads for the program, under [`UNITS`]. The one named
/// `interface.conf` hands the workshop its sockets.
const FILES: [(&str, &str); 5] = [
    (
        "industry-workshop-ui.socket",
        include_str!("../../../../deploy/workshop/industry-workshop-ui.socket"),
    ),
    (
        "industry-workshop-mill.socket",
        include_str!("../../../../deploy/workshop/industry-workshop-mill.socket"),
    ),
    (
        PROGRAM_UNIT,
        include_str!("../../../../deploy/workshop/industry-interface.service"),
    ),
    (
        "industry-interface.service.d/zzzz-interface.conf",
        include_str!("../../../../deploy/workshop/zzzz-interface.conf"),
    ),
    (
        "industry-workshop.service.d/interface.conf",
        include_str!("../../../../deploy/workshop/interface.conf"),
    ),
];

/// The files of the program's units, as (path under systemd's folder, text).
pub fn program_units() -> Vec<(String, String)> {
    let fill = |text: &str| {
        text.replace("@PROGRAM_USER@", PROGRAM_USER)
            .replace("@AGENT_USER@", AGENT_USER)
            .replace("@STATE@", STATE)
            .replace("@KEYS@", KEYS)
            .replace("@AGENT_ROOT@", AGENT_ROOT)
            .replace("@RELAY_HOME@", RELAY_HOME)
    };
    FILES
        .iter()
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .collect()
}

pub(super) fn puts() -> impl Iterator<Item = Put> {
    program_units().into_iter().map(|(name, text)| Put {
        path: format!("{UNITS}/{name}"),
        owner: "root",
        mode: "0644",
        text,
    })
}

/// The folders of the drop-ins among [`FILES`].
fn dropin_folders() -> impl Iterator<Item = String> {
    FILES
        .iter()
        .filter_map(|(name, _)| name.split_once('/'))
        .map(|(folder, _)| format!("{UNITS}/{folder}"))
}

/// Stops unless the program's user `$1` is one that nobody signs in as and
/// that shares its uid and its group with nobody, and the three users have three uids:
/// each socket goes by the uid and by the group.
pub const USERS_APART_SH: &str = "set -eu; no() { echo \"$*\" >&2; exit 1; }; \
     u=$(id -u \"$1\"); a=$(id -u \"$2\"); w=$(id -u \"$3\"); \
     [ \"$u\" != 0 ] || no \"the user $1 is root\"; \
     [ \"$u\" != \"$a\" ] || no \"the users $1 and $2 have one uid\"; \
     [ \"$u\" != \"$w\" ] || no \"the users $1 and $3 have one uid\"; \
     [ \"$a\" != \"$w\" ] || no \"the users $2 and $3 have one uid\"; \
     same=$(getent passwd | awk -F: -v id=\"$u\" -v u=\"$1\" '$3 == id && $1 != u { print $1 }'); \
     [ -z \"$same\" ] || no \"the uid of the user $1 is also the uid of $same\"; \
     shell=$(getent passwd \"$1\" | cut -d: -f7); \
     case \"$shell\" in */nologin|*/false) ;; *) no \"the user $1 has a shell: $shell\";; esac; \
     groups=$(id -Gn \"$1\"); \
     [ \"$groups\" = \"$1\" ] || no \"the user $1 is in the groups $groups, not in its own alone\"; \
     others=$(getent group \"$1\" | cut -d: -f4); \
     [ -z \"$others\" ] || no \"the group $1 has other members: $others\"; \
     g=$(id -g \"$1\"); \
     also=$(getent passwd | awk -F: -v g=\"$g\" -v u=\"$1\" '$4 == g && $1 != u { print $1 }'); \
     [ -z \"$also\" ] || no \"the group $1 is also the group of $also\"";

/// The program's user, checked, and the folders its drop-ins go into, before
/// any of its files.
pub(super) fn user_steps() -> Built<Vec<Step>> {
    let mut steps = vec![
        unless(
            exec(
                "make the user of the Interface's program",
                &[
                    "useradd",
                    "--system",
                    "--user-group",
                    "--no-create-home",
                    "--shell",
                    "/usr/sbin/nologin",
                    PROGRAM_USER,
                ],
            )?,
            ON,
            root(&["id", "-u", PROGRAM_USER])?,
        ),
        exec(
            "check that the program's user is nobody else's",
            &[
                "sh",
                "-c",
                USERS_APART_SH,
                "apart",
                PROGRAM_USER,
                AGENT_USER,
                USER,
            ],
        )?,
    ];
    for folder in dropin_folders() {
        steps.push(super::dir_of("root", &folder, "0755")?);
    }
    Ok(steps)
}

/// Whether both users the sockets go by are there. One that is made again has
/// another uid, which the workshop reads only when it starts.
pub(super) fn users_there<R: Runner>(r: &R) -> bool {
    [PROGRAM_USER, AGENT_USER].iter().all(|user| {
        root(&["id", "-u", user]).is_ok_and(|ask| {
            r.machines()
                .exec(&Target::Service(ON), &ask)
                .is_ok_and(|out| out.ended.ok())
        })
    })
}

/// A socket does not start while the service it is for runs, so the workshop
/// stops before the restart that hands it both.
pub(super) fn before_the_restart() -> Built<Step> {
    exec(
        "stop the workshop to hand it its sockets",
        &argv_owners::systemd_argv("stop", &[], WORKSHOP_UNIT),
    )
}

/// The wait until the program answers on `port`, which it does only once it
/// has heard the workshop on its socket.
pub(super) fn answers(port: u16) -> Built<Step> {
    let url = format!("http://127.0.0.1:{port}/health");
    step(
        "wait for the Interface's program to answer (its log: journalctl -u industry-interface, \
         in the container)",
        ON,
        root(&[
            "curl",
            "-q",
            "-sS",
            "-f",
            "-o",
            "/dev/null",
            "--max-time",
            "5",
            "--retry",
            "45",
            "--retry-delay",
            "2",
            "--retry-max-time",
            "90",
            "--retry-all-errors",
            &url,
        ])?,
        STEP_BOUND,
    )
}

/// In systemd's folder `$1`, with the program at `$2` and the applied mark at
/// `$3`: forgets the mark, stops the program, the workshop and the sockets,
/// takes every file of [`FILES`] away and has systemd read what is left. Where
/// none of them is there it does nothing, and the workshop runs on. A folder of
/// drop-ins that is a link goes itself, and what it leads to stays.
pub fn program_down_sh() -> String {
    let files: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
    let units = [
        PROGRAM_UNIT,
        WORKSHOP_UNIT,
        "industry-workshop-ui.socket",
        "industry-workshop-mill.socket",
    ];
    let (files, units) = (files.join(" "), units.join(" "));
    format!(
        "set -eu; cd -- \"$1\"; any=; \
         for f in {files} \"$2\"; do \
         if [ -e \"$f\" ] || [ -L \"$f\" ]; then any=1; fi; done; \
         if [ -z \"$any\" ]; then exit 0; fi; \
         rm -f -- \"$3\"; \
         for u in {units}; do if [ -e \"$u\" ]; then systemctl stop \"$u\"; fi; done; \
         for f in {files}; do d=$(dirname -- \"$f\"); \
         if [ \"$d\" = . ] || [ ! -L \"$d\" ]; then rm -f -- \"$f\"; \
         elif [ -e \"$f\" ] || [ -L \"$f\" ]; then rm -f -- \"$d\"; fi; done; \
         rm -f -- \"$2\"; \
         for d in industry-interface.service.d industry-workshop.service.d; do \
         if [ -d \"$d\" ] && [ ! -L \"$d\" ]; then \
         rmdir --ignore-fail-on-non-empty -- \"$d\"; fi; done; \
         systemctl --quiet daemon-reload"
    )
}

/// [`program_out`]'s script as a person runs it in the container.
pub fn program_down_command() -> String {
    format!(
        "sh -c '{}' take-down {UNITS} /usr/local/bin/{PROGRAM} {APPLIED}",
        program_down_sh()
    )
}

/// What a release that has the people's address itself finds of the program
/// in the container, taken away ([`program_down_sh`]). The user stays: it has no
/// shell and owns nothing. The workshop is left stopped when anything was
/// there, so its start has to follow.
fn program_down() -> Built<Step> {
    machine::in_root(
        "take away what hands the people's address to the Interface's program",
        ON,
        &[
            "sh",
            "-c",
            &program_down_sh(),
            "take-down",
            UNITS,
            &format!("/usr/local/bin/{PROGRAM}"),
            APPLIED,
        ],
    )
}

/// [`program_down`] on a container that is there and may be stopped: it starts
/// first, since it would come up with the program in it later.
pub fn program_out() -> Built<Vec<Step>> {
    let mut steps = machine::started_steps(ON, "start the workshop's container")?;
    steps.push(program_down()?);
    Ok(steps)
}

/// In systemd's folder `$1`, with the program at `$2`: whether nothing is there
/// that [`program_down_sh`] takes away.
pub fn program_is_out_sh() -> String {
    let files: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
    format!(
        "cd -- \"$1\" || exit 1; for f in {} \"$2\"; do \
         if [ -e \"$f\" ] || [ -L \"$f\" ]; then exit 1; fi; done",
        files.join(" ")
    )
}

/// Whether there is a container that may hold the program.
pub(super) fn is_there<R: Runner>(r: &R) -> Result<bool, Stop> {
    super::has_container(r).map_err(|e| {
        Stop::Failed(format!(
            "cannot tell whether the workshop's container is there: {e}"
        ))
    })
}

/// The program taken out of the container that [`is_there`], before `workshop
/// create` writes the proxy's names. A run that ends after
/// this is put right by the next: the applied mark is gone, so that one starts
/// the workshop. `taken` is set where something was there.
pub(super) fn clear<R: Runner>(
    r: &R,
    taken: &mut bool,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    machine::started_steps(ON, "start it")
        .and_then(|steps| run_steps(r, &steps, say))
        .map_err(Stop::Failed)?;
    let program = format!("/usr/local/bin/{PROGRAM}");
    let ask = root(&["sh", "-c", &program_is_out_sh(), "is-out", UNITS, &program])
        .map_err(Stop::Failed)?;
    let out = r.machines().exec(&Target::Service(ON), &ask);
    if out.is_ok_and(|out| out.ended.ok()) {
        return Ok(());
    }
    *taken = true;
    program_down()
        .and_then(|step| run_steps(r, &[step], say))
        .map_err(Stop::Failed)
}

/// Whether the workshop's container says that the workshop does not run.
pub fn workshop_is_down<R: Runner>(r: &R) -> bool {
    let ask = argv_owners::systemd_argv("is-active", &["--quiet"], WORKSHOP_UNIT);
    root(&ask).is_ok_and(|ask| {
        r.machines()
            .exec(&Target::Service(ON), &ask)
            .is_ok_and(|out| !out.ended.ok())
    })
}
