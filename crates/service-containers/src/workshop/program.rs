//! The Interface's program in the workshop's container: its user, its unit,
//! the socket that holds the people's address for it, and the sockets by
//! which the workshop leaves it that address: the program's, those of the
//! factories' sessions for the queue, and the port of the annexes and the
//! senders (tehas-app/tehas-interface#116).
//!
//! The queue's sockets are always made. The rest is made only where
//! [`SERVED_BY`] says [`ServedBy::Program`]: else `workshop create` makes none
//! of it and takes away what it finds.

use std::net::SocketAddr;

use port_site::sites::MILLS_ENV;

use super::mills::Mill;
use super::{
    AGENT_ROOT, AGENT_USER, APPLIED, KEYS, ON, Put, RELAY_HOME, STATE, Stop, TEHAS_HOME, UNITS,
    USER, exec,
};
use crate::machine::{self, Built, root, step, unless};
use provision::create::{Runner, Step, run_steps};
use provision::{Ended, Fault, MachineState as _, Machines, Presence, STEP_BOUND, Target};
use settings::bridge::ANNEXES_PORT;

/// Who answers people at `[workshop] listen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServedBy {
    Workshop,
    /// The Interface's program, handed what it needs by [`program_units`].
    Program,
}

/// Who does in this release. No setting and no flag says it otherwise. The
/// program takes the address from [`PEOPLE_UNIT`] from v2.3.0-alpha.10 of
/// tehas-app/tehas-interface on, so this and the tag that `Cargo.toml` pins
/// change together.
pub const SERVED_BY: ServedBy = ServedBy::Program;

/// The program, and the user it runs as and the workshop answers.
pub const PROGRAM: &str = "industry-interface";
pub const PROGRAM_USER: &str = "interface";

const PROGRAM_UNIT: &str = "industry-interface.service";
/// The unit that holds the people's address, whether the program runs or not.
const PEOPLE_UNIT: &str = "industry-interface.socket";
const WORKSHOP_UNIT: &str = "industry-workshop.service";

/// The drop-in that hands the workshop the program's socket and the annexes'
/// port. It is written last and goes first: wherever a run is cut off, a
/// workshop that starts has all it names, and the queue's sockets of
/// [`MILLS_HAND_OVER`], or answers people itself.
const HANDS_OVER: &str = "industry-workshop.service.d/interface.conf";

/// The drop-in that hands the workshop the queue's sockets.
const MILLS_HAND_OVER: &str = "industry-workshop.service.d/mills.conf";

/// The files, under [`UNITS`], by which the program has the people's address, in
/// the order in which they are taken away: none names one that went before it.
/// They are written in the other order, after those of [`MILLS`]. A `create` that
/// leaves the address with the workshop takes these away, and no other.
const SWITCH: [(&str, &str); 6] = [
    (
        HANDS_OVER,
        include_str!("../../../../deploy/workshop/interface.conf"),
    ),
    (
        PEOPLE_UNIT,
        include_str!("../../../../deploy/workshop/industry-interface.socket"),
    ),
    (
        "industry-workshop-ui.socket",
        include_str!("../../../../deploy/workshop/industry-workshop-ui.socket"),
    ),
    (
        "industry-workshop-annex.socket",
        include_str!("../../../../deploy/workshop/industry-workshop-annex.socket"),
    ),
    (
        PROGRAM_UNIT,
        include_str!("../../../../deploy/workshop/industry-interface.service"),
    ),
    (
        "industry-interface.service.d/zzzz-interface.conf",
        include_str!("../../../../deploy/workshop/zzzz-interface.conf"),
    ),
];

/// Eight hex digits in a shell's pattern: a factory's identifier.
macro_rules! id {
    () => {
        "[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]"
    };
}

/// The files of the queue's own sockets, in the same order: one for each
/// factory, by a pattern that is a file's name nowhere. The workshop is handed
/// them whoever has the people's address, so only the way back to a release
/// that does not know them takes them away.
const MILLS: [&str; 2] = [
    MILLS_HAND_OVER,
    concat!("industry-workshop-mill-", id!(), ".socket"),
];

/// The files of every factory's sessions, as patterns, for the way back to a
/// release that knows none of them. The way back goes by them and not by the
/// settings, so one that was taken out or renamed is not left behind.
const SESSIONS: [&str; 4] = [
    concat!("sockets.target.wants/industry-agent-", id!(), ".socket"),
    concat!("industry-agent-", id!(), ".socket"),
    concat!("industry-agent-", id!(), "@.service.d/*.conf"),
    concat!("industry-agent-", id!(), "@.service"),
];

/// The unit of the socket for the queue of `mill`.
fn queue_socket(mill: &str) -> String {
    format!("industry-workshop-{mill}.socket")
}

/// The files of the queue's sockets for `mills`, in the order of [`MILLS`].
fn mill_units(mills: &[Mill]) -> Vec<(String, String)> {
    let units: Vec<String> = mills.iter().map(|m| queue_socket(&m.user())).collect();
    let names: Vec<&str> = mills.iter().map(|m| m.factory.as_str()).collect();
    let hands_over = include_str!("../../../../deploy/workshop/mills.conf")
        .replace("@SOCKETS@", &units.join(" "))
        .replace("@MILLS_ENV@", MILLS_ENV)
        .replace("@FACTORIES@", &names.join(" "));
    let sockets = mills.iter().zip(units).map(|(mill, unit)| {
        let text = include_str!("../../../../deploy/workshop/industry-workshop-mill.socket")
            .replace("@FACTORY@", &mill.factory)
            .replace("@MILL@", &mill.user());
        (unit, text)
    });
    [(MILLS_HAND_OVER.to_owned(), hands_over)]
        .into_iter()
        .chain(sockets)
        .collect()
}

/// The files of the program's units and of the queue's sockets for `mills`, as
/// (path under systemd's folder, text), where people are answered at `listen`.
pub fn program_units(listen: SocketAddr, mills: &[Mill]) -> Vec<(String, String)> {
    let fill = |text: &str| {
        text.replace("@LISTEN@", &listen.to_string())
            .replace("@ANNEXES_PORT@", &ANNEXES_PORT.to_string())
            .replace("@PROGRAM_USER@", PROGRAM_USER)
            .replace("@STATE@", STATE)
            .replace("@KEYS@", KEYS)
            .replace("@AGENT_ROOT@", AGENT_ROOT)
            .replace("@MILLS_ROOT@", super::mills::ROOT)
            .replace("@RELAY_HOME@", RELAY_HOME)
    };
    let switch = SWITCH.iter();
    switch
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .chain(mill_units(mills))
        .collect()
}

/// All the files of this release's that an earlier one does not know: first
/// those by which the address is handed over, last those of the sessions.
fn all_files() -> Vec<&'static str> {
    let own = MILLS.into_iter().chain(SESSIONS);
    switch_files().into_iter().chain(own).collect()
}

/// The files as they are written: those of the queue's sockets, and of the
/// program where people are answered `at` an address by it.
pub(super) fn puts(at: Option<SocketAddr>, mills: &[Mill]) -> impl Iterator<Item = Put> {
    let files = at.map_or_else(|| mill_units(mills), |listen| program_units(listen, mills));
    files.into_iter().rev().map(|(name, text)| Put {
        path: format!("{UNITS}/{name}"),
        owner: "root".to_owned(),
        mode: "0644",
        text,
    })
}

/// The folder of the workshop's drop-ins, whoever has the people's address.
pub(super) fn dropins() -> Built<Step> {
    super::dir_of("root", &format!("{UNITS}/{WORKSHOP_UNIT}.d"), "0755")
}

/// The workshop is handed its sockets by a start: systemd opens none for a
/// service that runs.
pub(super) fn stop_to_hand_over() -> Built<Step> {
    exec(
        STOP_TO_HAND_OVER,
        &argv_owners::systemd_argv("stop", &[], WORKSHOP_UNIT),
    )
}

/// The unit of the queue's socket `$1`, which nobody is to ask on any more.
const QUEUE_OUT_SH: &str = "set -eu; cd /etc/systemd/system; if [ -e \"$1\" ]; then \
     systemctl stop \"$1\"; rm -f -- \"$1\"; systemctl --quiet daemon-reload; fi";

/// Takes away the queue's socket for the factory's user `mill`, once the
/// workshop runs with a drop-in that does not name it.
pub(super) fn queue_out(mill: &str) -> Built<Step> {
    exec(
        &format!("take away the queue's socket of {mill}"),
        &["sh", "-c", QUEUE_OUT_SH, "queue-out", &queue_socket(mill)],
    )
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

/// The program's user, checked, and the folder its drop-ins go into, before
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
    let folder = format!("{UNITS}/{PROGRAM_UNIT}.d");
    steps.push(super::dir_of("root", &folder, "0755")?);
    steps.push(low_ports_are_roots()?);
    Ok(steps)
}

/// The kernel's limit under which a port is root's to open, held for
/// [`ANNEXES_PORT`]: the file that sets it at each boot, and where the kernel
/// says it.
const LIMIT_FILE: &str = "/etc/sysctl.d/zz-industry-annex.conf";
const LIMIT: &str = "/proc/sys/net/ipv4/ip_unprivileged_port_start";
const LIMIT_LINE: &str = "net.ipv4.ip_unprivileged_port_start = 1024";

/// Whether the file `$1` is `$3` alone and the kernel's word in `$2` is 1024.
pub const LIMIT_STANDS_SH: &str =
    "[ \"$(cat -- \"$1\")\" = \"$3\" ] && [ \"$(cat -- \"$2\")\" = 1024 ]";

/// Writes `$3` as the file `$1`, has systemd's `$4` set it, and reads in `$2`
/// what the kernel says then: anything but 1024 is refused.
pub const SET_LIMIT_SH: &str = "set -eu; umask 022; mkdir -p -- \"$(dirname -- \"$1\")\"; \
     printf '%s\\n' \"$3\" >\"$1.new\"; mv -fT -- \"$1.new\" \"$1\"; \"$4\" \"$1\" || :; \
     is=$(cat -- \"$2\") || is=; if [ \"$is\" = 1024 ]; then exit 0; fi; \
     echo \"$2 is ${is:-not there}, not 1024: the port of the annexes and the senders does not \
     open. Another file of /etc/sysctl.d may set it\" >&2; exit 1";

fn low_ports_are_roots() -> Built<Step> {
    Ok(unless(
        exec(
            "keep the ports below 1024 root's",
            &[
                "sh",
                "-c",
                SET_LIMIT_SH,
                "set-limit",
                LIMIT_FILE,
                LIMIT,
                LIMIT_LINE,
                "/usr/lib/systemd/systemd-sysctl",
            ],
        )?,
        ON,
        root(&[
            "sh",
            "-c",
            LIMIT_STANDS_SH,
            "limit-stands",
            LIMIT_FILE,
            LIMIT,
            LIMIT_LINE,
        ])?,
    ))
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

/// In systemd's folder `$1`: the people's address let go when the unit of
/// before names another than `$2`. The socket goes first, since a request that
/// waits there would start the program again.
pub const LET_GO_SH: &str = "set -eu; cd -- \"$1\"; s=industry-interface.socket; \
     if [ ! -e \"$s\" ] || grep -qxF -- \"ListenStream=$2\" \"$s\"; then exit 0; fi; \
     systemctl stop \"$s\"; systemctl stop industry-interface.service";

/// The first step of a run at which nobody answers people for a while.
const STOP_TO_HAND_OVER: &str = "stop the workshop to hand it its sockets";

/// `steps` in two: those with the workshop as it was, and those from
/// [`STOP_TO_HAND_OVER`] on.
pub(super) fn at_the_stop(mut steps: Vec<Step>) -> (Vec<Step>, Vec<Step>) {
    let at = steps.iter().position(|step| step.what == STOP_TO_HAND_OVER);
    let after = steps.split_off(at.unwrap_or(steps.len()));
    (steps, after)
}

/// What a run says before it writes the names by which the program gets the
/// address of a workshop that still answers people.
pub(super) const TURNS: &str = "Caddy changes before the workshop does: until the workshop has \
    started again, annexes and senders get no answer, everyone shares the sign-ins of one address, \
    and where the answer names and [workshop] url have different suffixes the pages under names \
    read 404";

/// The same where a run before this one ended past Caddy's change and the
/// workshop runs on: with the names of now they have their answers again, until
/// this run says [`TURNS`].
pub(super) const TURNED: &str = "a run before this one ended between Caddy and the workshop: \
    until Caddy has started again, annexes and senders get no answer, everyone shares the \
    sign-ins of one address, and where the answer names and [workshop] url have different \
    suffixes the pages under names read 404";

/// A socket does not start while the service it is for runs, so the workshop
/// stops, and the program with it, before the restart that hands each its own.
/// Then the people's address is held at `listen`, by the unit of `last` that
/// [`puts`] has for it: written only here, so that an address of before is let go and the
/// new one held with nothing in between. An address that stays is held all
/// along, and a request that waits there starts the new program: it answers
/// once the workshop does, which starts it anew.
pub(super) fn before_the_restart(listen: SocketAddr, last: &[&Put]) -> Built<Vec<Step>> {
    let file = |name| {
        let found = last.iter().find(|p| is_at(p, name));
        super::put(found.ok_or_else(|| format!("no text for {name}"))?)
    };
    Ok(vec![
        exec(
            "have the program's unit run the program",
            &["rm", "-f", "--", &format!("{RUN_UNITS}/{WAITS_FILE}")],
        )?,
        stop_to_hand_over()?,
        exec(
            "let go of an address people are no longer answered at",
            &["sh", "-c", LET_GO_SH, "let-go", UNITS, &listen.to_string()],
        )?,
        file(PEOPLE_UNIT)?,
        file(HANDS_OVER)?,
        exec(
            "systemd: read who has the people's address",
            &argv_owners::systemd_argv_no_unit("daemon-reload", &[]),
        )?,
        exec(
            "hold the people's address",
            &argv_owners::systemd_argv("start", &[], PEOPLE_UNIT),
        )?,
        // One that runs was started by a request that waits, or sleeps since
        // a way back that ended early. Never a stop: a request that waits
        // would start it again, in the middle.
        exec(
            "have a unit that runs already run this release's program",
            &argv_owners::systemd_argv("try-restart", &[], PROGRAM_UNIT),
        )?,
    ])
}

/// Whether [`before_the_restart`] writes `p`, and not the step that writes the
/// other units: what holds the people's address, and what hands it over.
pub(super) fn is_last(p: &Put) -> bool {
    is_at(p, PEOPLE_UNIT) || is_at(p, HANDS_OVER)
}

fn is_at(p: &Put, name: &str) -> bool {
    p.path.strip_prefix(UNITS) == Some(&format!("/{name}"))
}

/// How the scripts say that the program does not answer.
macro_rules! no_answer {
    () => {
        "the Interface's program does not answer"
    };
}

/// That, and what systemd has of the program: with its address held a request
/// waits, and the unit may be between two starts. The program's own words are
/// not in it ([`last_words`]), and neither are curl's, which would stand first.
macro_rules! says_why {
    () => {
        concat!(
            "is=$(systemctl show -p ActiveState -p SubState -p ExecMainStatus \
             industry-interface.service | paste -sd' ' -); echo \"",
            no_answer!(),
            ". systemd: $is\" >&2; exit 1"
        )
    };
}

/// Asks `$1` until the program answers there, or says why it does not.
pub const ANSWERS_SH: &str = concat!(
    "if curl -q -s -f -o /dev/null --max-time 5 --retry 45 --retry-delay 2 \
     --retry-max-time 90 --retry-all-errors \"$1\" 2>/dev/null; then exit 0; fi; ",
    says_why!()
);

/// Whether the program runs and answers at `$1` now, or why not. One that does
/// not run is not asked, since a request would start it.
pub const AILS_SH: &str = concat!(
    "if systemctl is-active --quiet industry-interface.service && \
     curl -q -s -f -o /dev/null --max-time 5 \"$1\" 2>/dev/null; then exit 0; fi; ",
    says_why!()
);

/// The last entry the program wrote into the journal, as far as anybody reads
/// it.
pub const LAST_ENTRY_SH: &str = "journalctl -q --no-pager -o cat -n 1 \
     _SYSTEMD_UNIT=industry-interface.service | head -c 4096";

/// The most characters of a program's line that are shown.
const LINE_MAX: usize = 200;

/// `entry`, what a program wrote, as it may stand on root's terminal in a line
/// of industry's: its first line that is not empty, without a character that
/// steers the terminal or hides, cut, and in quotes that it cannot close.
pub fn quoted(entry: &[u8]) -> Option<String> {
    quoted_to(entry, LINE_MAX)
}

/// [`quoted`], cut after `most` characters.
fn quoted_to(entry: &[u8], most: usize) -> Option<String> {
    let text = String::from_utf8_lossy(entry);
    let shown = |line: &str| {
        let seen = line.chars().filter(|c| !wire::view_list::hides_char(*c));
        let seen: String = seen.map(|c| if c == '"' { '\'' } else { c }).collect();
        seen.trim().to_owned()
    };
    let line = text.lines().map(shown).find(|line| !line.is_empty())?;
    let mut cut: String = line.chars().take(most).collect();
    if cut.len() < line.len() {
        cut.push('\u{2026}');
    }
    Some(format!("\"{cut}\""))
}

/// The program's last line, said to be its own.
fn last_words<R: Runner>(r: &R) -> String {
    let entry = root(&["sh", "-c", LAST_ENTRY_SH, "last-entry"])
        .ok()
        .and_then(|ask| r.machines().exec(&Target::Service(ON), &ask).ok());
    match entry.and_then(|out| quoted(&out.stdout)) {
        Some(line) => format!("its last line: {line}"),
        None => "it wrote no line".to_owned(),
    }
}

/// What the program wrote in the last day of requests that came past industry's
/// proxy, without the lines that only count. First each kind of line that tells
/// how visitors count, once, and then three of those with a name that somebody
/// asked for: anybody can ask for many. It ends in failure where the journal
/// was not read to its end.
pub const PAST_PROXY_SH: &str = r#"{ journalctl -q --no-pager -o cat --since=-1day \
    _SYSTEMD_UNIT=industry-interface.service || echo unread; } | awk '
    $0 == "unread" { unread = 1; next }
    index($0, "more in the last minute") { next }
    index($0, "and not with its word") { without = $0; next }
    index($0, "from this machine itself") { here = $0; next }
    index($0, "a request came past industry") { past = $0; next }
    index($0, "did not come through a proxy") && !($0 in seen) && names < 3 {
        seen[$0]; name[++names] = $0
    }
    END {
        if (without) print without
        if (past) print past
        if (here) print here
        for (n = 1; n <= names; n++) print substr(name[n], 1, 1000)
        exit unread
    }'"#;

/// The most characters of such a line that are shown: the program's longest
/// whole, with what it says to do last.
const PAST_LINE_MAX: usize = 400;

/// What the program wrote of requests that came past industry's proxy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PastProxy {
    /// Its lines, in quotes.
    pub lines: Vec<String>,
    /// Its log could not be read, or not to its end.
    pub unread: bool,
}

/// Those lines, where `by` has the people's address. Nothing where the
/// container does not run, which is another line's to say.
pub fn came_past_the_proxy<R: Runner>(r: &R, by: ServedBy) -> PastProxy {
    if by == ServedBy::Workshop || !crate::workshop_runs(r) {
        return PastProxy::default();
    }
    let said = root(&["sh", "-c", PAST_PROXY_SH, "past-proxy"])
        .ok()
        .and_then(|ask| r.machines().exec(&Target::Service(ON), &ask).ok());
    let Some(said) = said else {
        return PastProxy {
            unread: true,
            ..PastProxy::default()
        };
    };
    let lines = said.stdout.split(|b| *b == b'\n');
    PastProxy {
        lines: lines.filter_map(|l| quoted_to(l, PAST_LINE_MAX)).collect(),
        unread: !said.ended.ok(),
    }
}

/// The sockets [`HANDS_OVER`] and [`MILLS_HAND_OVER`] name. The workshop leaves
/// people's address to the program where it is handed all of them.
const HANDED: [&str; 3] = [
    "industry-workshop-ui.socket",
    MILLS[1],
    "industry-workshop-annex.socket",
];

/// Which of [`HANDED`] systemd could not open, to follow the words that nobody
/// answers. Empty where it opened them all.
pub fn sockets_not_open<R: Runner>(r: &R) -> String {
    let failed = |unit: &&str| {
        let ask = &["--state=failed", "--plain", "--no-legend"];
        let out = root(&argv_owners::systemd_argv("list-units", ask, unit))
            .ok()
            .and_then(|ask| r.machines().exec(&Target::Service(ON), &ask).ok());
        let said = out.map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
        let first = |line: &str| line.split_whitespace().next().map(str::to_owned);
        said.unwrap_or_default()
            .lines()
            .filter_map(first)
            .collect::<Vec<_>>()
    };
    HANDED
        .iter()
        .flat_map(failed)
        .map(|unit| format!("; systemd could not open {unit} (its log: journalctl -u {unit})"))
        .collect()
}

/// `why` a run ended, with the program's last line where it did not answer,
/// and what kept the workshop from starting behind it.
pub(super) fn with_last_words<R: Runner>(r: &R, why: String) -> String {
    match why.contains(no_answer!()) {
        true => format!("{why}; {}{}", last_words(r), sockets_not_open(r)),
        false => why,
    }
}

/// The wait until the program answers on `port`, which it does only once it
/// has heard the workshop on its socket.
pub(super) fn answers(port: u16) -> Built<Step> {
    let url = format!("http://127.0.0.1:{port}/health");
    step(
        "wait for the Interface's program to answer (its log: journalctl -u industry-interface, \
         in the container)",
        ON,
        root(&["sh", "-c", ANSWERS_SH, "answers", &url])?,
        STEP_BOUND,
    )
}

/// Why nobody answers people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NobodyAnswers {
    /// The workshop does not run, and `workshop create` starts it: a run ended
    /// on the way, or the workshop is handed its sockets.
    CreateStarts,
    /// The workshop does not run, and all is applied, so `create` leaves it as
    /// it is: systemd starts it.
    SystemdStarts,
    /// The program does not answer, in words for a person: it may end over and
    /// over and be started again each time, and its unit never counts as failed.
    Program(String),
}

/// Why nobody answers people now, where `by` has their address, on `port`. None
/// where somebody does, or where nobody can tell. A container that is stopped or
/// not there answers none of the questions: `workshop create` starts or makes it.
pub fn nobody_answers<R: Runner>(r: &R, by: ServedBy, port: u16) -> Option<NobodyAnswers> {
    container_says(r, by, port)
        .or_else(|| container_is_down(r).then_some(NobodyAnswers::CreateStarts))
}

/// [`nobody_answers`], as far as the container says it. The program is asked only
/// where the workshop is handed its sockets.
fn container_says<R: Runner>(r: &R, by: ServedBy, port: u16) -> Option<NobodyAnswers> {
    let ask = |args: &[&str]| {
        let ask = root(args).ok()?;
        r.machines().exec(&Target::Service(ON), &ask).ok()
    };
    if workshop_is_down(r) {
        let applied = ask(&["test", "-e", APPLIED])?.ended.ok();
        return Some(match by {
            ServedBy::Workshop if applied => NobodyAnswers::SystemdStarts,
            _ => NobodyAnswers::CreateStarts,
        });
    }
    let handed = ask(&["test", "-e", &format!("{UNITS}/{HANDS_OVER}")])?;
    if !handed.ended.ok() {
        return None;
    }
    let url = format!("http://127.0.0.1:{port}/health");
    let out = ask(&["sh", "-c", AILS_SH, "ails", &url])?;
    (!out.ended.ok()).then(|| {
        NobodyAnswers::Program(format!(
            "{}; {} (its log: journalctl -u industry-interface, in the workshop's container)",
            out.said.trim(),
            last_words(r)
        ))
    })
}

/// The drop-in that has the program's unit run [`WAITS`] and not the program,
/// under `/run`, so that no boot keeps it.
const WAITS_FILE: &str = "industry-interface.service.d/zzzz-waits.conf";
const RUN_UNITS: &str = "/run/systemd/system";
const WAITS: &str = "[Service]\\nExecStart=\\nExecStart=/usr/bin/sleep infinity\\n";

/// The files that hold the people's address while [`program_waits_sh`] stands.
fn holds_the_address(name: &str) -> bool {
    name == PEOPLE_UNIT || name == PROGRAM_UNIT || name.starts_with("industry-interface.service.d/")
}

/// In systemd's folder `$1`, with the program at `$2`, the applied mark at `$3`
/// systemd's folder under /run `$4` and the adapter hosts' folder `$5`: forgets
/// the mark, stops the people's socket, the program, the workshop and all its
/// sockets, opens the way to the hosts' sockets for the agent of before, takes
/// every file of [`all_files`] away and has systemd read what is left. This is
/// the way back to an earlier release. Where none of them is there it does nothing, and the
/// workshop runs on. A folder of drop-ins that is a link goes itself, and what
/// it leads to stays.
pub fn program_down_sh() -> String {
    let files = all_files();
    // The socket first: a request that waits there starts the program again.
    let units = [
        PEOPLE_UNIT,
        PROGRAM_UNIT,
        WORKSHOP_UNIT,
        HANDED[0],
        HANDED[1],
        HANDED[2],
        SESSIONS[1],
    ];
    // Once no socket starts another, and before the earlier release's fence,
    // which knows no user of theirs. That release leaves a folder that stands
    // as it is, and its agent passes through one that is open to all.
    let also = format!(
        "systemctl stop 'industry-agent-*@*.service'; \
         for d in \"$5\"/*/agent; do if [ -d \"$d\" ] && [ ! -L \"$d\" ]; then \
         chmod 0711 -- \"$d\"; fi; done; {}",
        takes_the_waits()
    );
    take_away_sh(&files, "", &units, &files, &also)
}

/// [`program_down_sh`] for a `create` of this release that leaves the address
/// with the workshop: the files of [`SWITCH`] alone, so the queue's sockets stay
/// and are no reason to do anything.
pub fn switch_down_sh() -> String {
    let files = switch_files();
    let units = [
        PEOPLE_UNIT,
        PROGRAM_UNIT,
        WORKSHOP_UNIT,
        HANDED[0],
        HANDED[2],
    ];
    take_away_sh(&files, "", &units, &files, &takes_the_waits())
}

fn switch_files() -> Vec<&'static str> {
    SWITCH.iter().map(|(name, _)| *name).collect()
}

/// The part of both scripts that takes [`WAITS_FILE`] away.
fn takes_the_waits() -> String {
    format!(
        "rm -f -- \"$4/{WAITS_FILE}\"; d=$(dirname -- \"$4/{WAITS_FILE}\"); \
         if [ -d \"$d\" ]; then rmdir --ignore-fail-on-non-empty -- \"$d\"; fi; "
    )
}

/// [`switch_down_sh`] on the way to a workshop that answers people itself,
/// while the people's address stays held until right before it starts: the
/// program's unit runs `sleep` in the program's place. That holds the socket
/// and takes no request, so requests wait, and systemd, which starts a unit
/// for a request only while it does not run, starts nothing for them.
pub fn program_waits_sh() -> String {
    let units = [WORKSHOP_UNIT, HANDED[0], HANDED[2]];
    let all = switch_files();
    let files: Vec<&str> = all
        .iter()
        .copied()
        .filter(|name| !holds_the_address(name))
        .collect();
    let before = format!(
        "d=$(dirname -- \"$4/{WAITS_FILE}\"); mkdir -p -- \"$d\"; \
         printf '{WAITS}' >\"$4/{WAITS_FILE}\"; systemctl --quiet daemon-reload; \
         systemctl restart {PROGRAM_UNIT}; "
    );
    take_away_sh(&all, &before, &units, &files, "")
}

/// The script that stops `units` and takes `files` and the program away, where
/// the program or anything of `all` is there. `before` comes ahead of the stops,
/// and `also` between them and the files, by which a run that was cut off is known.
fn take_away_sh(all: &[&str], before: &str, units: &[&str], files: &[&str], also: &str) -> String {
    let (all, files, units) = (all.join(" "), files.join(" "), units.join(" "));
    format!(
        "set -eu; cd -- \"$1\"; any=; \
         for f in {all} \"$2\"; do \
         if [ -e \"$f\" ] || [ -L \"$f\" ]; then any=1; fi; done; \
         if [ -z \"$any\" ]; then exit 0; fi; \
         rm -f -- \"$3\"; {before}\
         for u in {units}; do if [ -e \"$u\" ]; then systemctl stop \"$u\"; fi; done; {also}\
         for f in {files}; do d=$(dirname -- \"$f\"); \
         if [ \"$d\" = . ] || [ ! -L \"$d\" ]; then rm -f -- \"$f\"; \
         elif [ -e \"$f\" ] || [ -L \"$f\" ]; then rm -f -- \"$d\"; fi; done; \
         rm -f -- \"$2\"; \
         for d in industry-interface.service.d industry-workshop.service.d {}; do \
         if [ -d \"$d\" ] && [ ! -L \"$d\" ]; then \
         rmdir --ignore-fail-on-non-empty -- \"$d\"; fi; done; \
         systemctl --quiet daemon-reload",
        concat!("industry-agent-", id!(), "@.service.d")
    )
}

/// [`program_out`]'s script as a person runs it in the container. The script
/// has single quotes of its own, so each is closed, escaped and reopened: the
/// person's shell hands it on as it is.
pub fn program_down_command() -> String {
    format!(
        "sh -c '{}' take-down {UNITS} /usr/local/bin/{PROGRAM} {APPLIED} {RUN_UNITS} {TEHAS_HOME}",
        program_down_sh().replace('\'', r"'\''")
    )
}

/// What a `create` that leaves the people's address with the workshop finds of
/// the program in the container, taken away ([`switch_down_sh`]). The user stays:
/// it has no shell and owns nothing. So does [`LIMIT_FILE`], which says what the
/// kernel does by itself. The workshop is left stopped when anything was
/// there, so its start has to follow.
pub(super) fn switch_down() -> Built<Step> {
    taken_away(TAKES_IT_AWAY, &switch_down_sh(), "take-down")
}

/// What the steps that take the program away say.
const TAKES_IT_AWAY: &str = "take away what hands the people's address to the Interface's program";

fn taken_away(what: &str, script: &str, name: &str) -> Built<Step> {
    let program = format!("/usr/local/bin/{PROGRAM}");
    machine::in_root(
        what,
        ON,
        &[
            "sh", "-c", script, name, UNITS, &program, APPLIED, RUN_UNITS, TEHAS_HOME,
        ],
    )
}

/// The way back ([`program_down_sh`]) on a container that is there and may be
/// stopped: it starts first, since it would come up with the program in it later.
pub fn program_out() -> Built<Vec<Step>> {
    let mut steps = machine::started_steps(ON, "start the workshop's container")?;
    steps.push(taken_away(TAKES_IT_AWAY, &program_down_sh(), "take-down")?);
    Ok(steps)
}

/// What [`program_out`] did, written to the disk.
pub fn out_to_the_disk() -> Built<Step> {
    machine::in_root(
        "write that to the container's disk",
        ON,
        &["sync", "-f", UNITS],
    )
}

/// Says the holds that stand in the memory of each of `factories`, before a
/// way back to a release that reads the memory of before: it knows none that
/// was set since. One that does not read is said and stops nothing.
pub fn say_holds<R: Runner>(
    r: &R,
    factories: &[String],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    run_steps(
        r,
        &machine::started_steps(ON, "start the workshop's container")?,
        say,
    )?;
    let mut any = false;
    for mill in factories.iter().map(|f| Mill::of(f)) {
        match super::mills::holds(r, &mill) {
            Ok(holds) => {
                for hold in holds {
                    any = true;
                    say(&format!("{}: a hold stands: {hold}", mill.factory));
                }
            }
            Err(e) => say(&format!("{}: its holds do not read: {e}", mill.factory)),
        }
    }
    if any {
        say(
            "the earlier release knows no hold that was set on this one: \
             set those that are still needed again, in its chat",
        );
    }
    Ok(())
}

/// In systemd's folder `$1`, with the program at `$2`: whether nothing is there
/// that [`switch_down_sh`] takes away.
pub fn program_is_out_sh() -> String {
    format!(
        "cd -- \"$1\" || exit 1; for f in {} \"$2\"; do \
         if [ -e \"$f\" ] || [ -L \"$f\" ]; then exit 1; fi; done",
        switch_files().join(" ")
    )
}

/// What [`clear`] found and did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Cleared {
    /// The run stopped the workshop, or was about to: something of the program
    /// was there, or the run writes what the workshop starts with.
    pub stopped: bool,
    /// The people's address is still held, for [`switch_down`] to let go of
    /// right before the workshop starts.
    pub held: bool,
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
/// the workshop.
/// Where systemd holds the people's address, it goes on holding it
/// ([`program_waits_sh`]).
pub(super) fn clear<R: Runner>(
    r: &R,
    cleared: &mut Cleared,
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
    cleared.stopped = true;
    cleared.held = root(&argv_owners::systemd_argv(
        "is-active",
        &["--quiet"],
        PEOPLE_UNIT,
    ))
    .is_ok_and(|ask| {
        r.machines()
            .exec(&Target::Service(ON), &ask)
            .is_ok_and(|out| out.ended.ok())
    });
    let out = match cleared.held {
        false => switch_down(),
        true => taken_away(
            "stop the Interface's program, and let people's requests wait for the workshop",
            &program_waits_sh(),
            "wait",
        ),
    };
    out.and_then(|step| run_steps(r, &[step], say))
        .map_err(Stop::Failed)
}

/// Whether the workshop is handed its sockets, so that the program has the
/// people's address. An error where its container does not say so.
pub(super) fn is_handed<R: Runner>(r: &R) -> Built<bool> {
    has_unit(r, HANDS_OVER)
}

/// Whether the file `name` is under [`UNITS`]. An error where the container does
/// not say so.
fn has_unit<R: Runner>(r: &R, name: &str) -> Built<bool> {
    let ask = root(&["test", "-e", &format!("{UNITS}/{name}")])?;
    let asked = r.machines().exec(&Target::Service(ON), &ask);
    let asked = asked.map_err(|e| e.to_string())?;
    match asked.ended {
        Ended::Exit(0) => Ok(true),
        // `test` writes nothing, so words are of whoever could not run it.
        Ended::Exit(1) if asked.said.is_empty() => Ok(false),
        _ => Err(asked.failure()),
    }
}

/// Who has the people's address on this host now, where `by` has it once
/// `workshop create` went through: the names are written for that one. Where
/// the container cannot say it, Caddy's file does.
pub(crate) fn served_now<R: Runner>(
    by: ServedBy,
    r: &R,
    l: &provision::layout::Layout,
) -> ServedBy {
    if by == ServedBy::Workshop {
        return by;
    }
    let at = format!("{UNITS}/{HANDS_OVER}");
    let gone = super::has_container(r).is_ok_and(|there| !there);
    let handed = !gone
        && match machine::read(r, ON, &at) {
            Ok(file) => file.is_some(),
            Err(_) => leads_to_the_port(l),
        };
    match handed {
        true => ServedBy::Program,
        false => ServedBy::Workshop,
    }
}

/// Whether Caddy's file sends the annexes and the senders to [`ANNEXES_PORT`].
fn leads_to_the_port(l: &provision::layout::Layout) -> bool {
    let to_the_port = [
        format!("name {}.incus", super::CONTAINER),
        format!("port {ANNEXES_PORT}"),
    ];
    std::fs::read_to_string(l.root.join("etc/caddy/Caddyfile")).is_ok_and(|names| {
        let lines: Vec<&str> = names.lines().map(str::trim).collect();
        lines.windows(2).any(|two| two == to_the_port)
    })
}

/// Whether Caddy sends the annexes and the senders to [`ANNEXES_PORT`] while the
/// workshop is not handed it, so that nobody hears them there: `workshop create`
/// writes Caddy's names first, and ended before the workshop's start. Nobody does
/// in a container that is down either. False where it cannot be asked.
pub fn annexes_unheard<R: Runner>(r: &R, l: &provision::layout::Layout) -> bool {
    leads_to_the_port(l)
        && (root(&["test", "-e", &format!("{UNITS}/{HANDS_OVER}")]).is_ok_and(|ask| {
            r.machines()
                .exec(&Target::Service(ON), &ask)
                .is_ok_and(|out| !out.ended.ok())
        }) || container_is_down(r))
}

/// Whether the workshop has its sockets while Caddy's names on this host do not
/// send the annexes and the senders to [`ANNEXES_PORT`]: they ask at the people's
/// address, where the program answers none of them. False on a host with no names,
/// and where the container cannot be asked.
pub fn annexes_led_past<R: Runner>(r: &R, l: &provision::layout::Layout) -> bool {
    super::names_of_init(l).is_some() && !leads_to_the_port(l) && is_handed(r) == Ok(true)
}

/// Whether a command in the workshop's container is refused since the container is
/// not running or not there, so that nothing in it can say that the workshop does
/// not run ([`workshop_is_down`]). It is for what a person is told. False where
/// there is no answer.
pub fn container_is_down<R: Runner>(r: &R) -> bool {
    root(&["true"]).is_ok_and(|ask| {
        let ran = r.machines().exec(&Target::Service(ON), &ask);
        matches!(ran, Err(Fault::NotRunning(_) | Fault::NotFound(_)))
    })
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

/// The annexes and the senders that `s` registers, by name. None without a
/// workshop, which they ask.
fn annexes_and_senders(s: &settings::Settings) -> Vec<String> {
    let Some(workshop) = &s.workshop else {
        return Vec::new();
    };
    let known = s.registry.iter().map(|spec| spec.name);
    known
        .filter(|name| settings::view::annex::registered(s, name).is_some())
        .map(|name| format!("annex {name:?}"))
        .chain(
            workshop
                .senders
                .keys()
                .map(|name| format!("workshop sender {name:?}")),
        )
        .collect()
}

/// What a host without names of industry's is told where the program has the
/// people's address: its own proxy has to know the annexes' port.
pub(super) fn own_proxy(s: &settings::Settings, names: bool) -> Option<String> {
    let who = annexes_and_senders(s);
    (!names && !who.is_empty()).then(|| {
        format!(
            "industry writes no names for a proxy on this host. Have your own proxy send the \
             landing site's /annex/, and the chat site's /api/<factory>/messages and what is \
             under it, to port {ANNEXES_PORT} of the workshop's container, from the bridge's \
             address and by the names of [workshop] url: that is where {} ask",
            who.join(", ")
        )
    })
}

/// Why nobody would reach the annexes and the senders of `s`, where the
/// Interface's program has the people's address, as `by` says. They have a
/// port of their own then, where the workshop answers Caddy, whose calls come
/// from the bridge's address, and nobody else. None where there is a bridge or
/// nobody to come, and where the workshop has the people's address, which
/// answers them too.
pub fn annexes_unreached(by: ServedBy, s: &settings::Settings) -> Option<String> {
    let why = match settings::bridge::bridge(s) {
        _ if by == ServedBy::Workshop => return None,
        Ok((at, _)) if at.is_loopback() || at.is_unspecified() => {
            format!("[gateway] listen {at} is no address of a bridge")
        }
        Ok(_) => return None,
        Err(why) => why,
    };
    let who = annexes_and_senders(s);
    (!who.is_empty()).then(|| {
        format!(
            "industry.toml: nobody would reach {}: the workshop answers them from the bridge's address alone: {why}",
            who.join(", ")
        )
    })
}

/// Whether people's requests wait in the workshop's container for nobody: a
/// `workshop create` that brought the workshop back to their address ended on
/// the way ([`program_waits_sh`]). A boot forgets it, and starts the workshop
/// at their address, since nothing asks for the people's socket any more.
pub fn people_wait<R: Runner>(r: &R) -> bool {
    root(&["test", "-e", &format!("{RUN_UNITS}/{WAITS_FILE}")]).is_ok_and(|ask| {
        r.machines()
            .exec(&Target::Service(ON), &ask)
            .is_ok_and(|out| out.ended.ok())
    })
}

/// Whether the workshop in its container is handed its sockets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Handed {
    Yes,
    /// The container runs and the workshop is not: one of a release before
    /// 2.3, or a `workshop create` ended on the way.
    No,
    /// The container runs and has no workshop yet: the `workshop create` that
    /// made it ended before it wrote the workshop's unit.
    HalfMade,
    /// There is no container.
    NotThere,
    /// The container is stopped, so nothing in it can be asked.
    Stopped,
    /// Nobody can tell, for this reason.
    NoAnswer(String),
}

/// The one question that the settings check of an upgrade, `init`, `workshop
/// create` and an annex's apply ask before they go by the sockets.
pub fn handed<R: Runner>(r: &R) -> Handed {
    match r.machines().state(&Target::Service(ON)) {
        Err(why) => Handed::NoAnswer(why.to_string()),
        Ok(Presence::Missing) => Handed::NotThere,
        Ok(Presence::Stopped) => Handed::Stopped,
        Ok(Presence::Running) => match is_handed(r) {
            Ok(true) => Handed::Yes,
            Ok(false) => match has_unit(r, WORKSHOP_UNIT) {
                Ok(true) => Handed::No,
                Ok(false) => Handed::HalfMade,
                Err(why) => Handed::NoAnswer(why),
            },
            Err(why) => Handed::NoAnswer(why),
        },
    }
}

/// Stops a workshop that is not handed its sockets, before a run puts its first
/// file: the unit of before would start this release's program without them. A
/// container that is not there has none, and one that is stopped is started and
/// asked then. `stopped` is set before the stop.
pub(crate) fn stop_unhandled<R: Runner>(
    r: &R,
    stopped: &mut bool,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let mut is = handed(r);
    if is == Handed::Stopped {
        machine::started_steps(ON, "start it")
            .and_then(|steps| run_steps(r, &steps, say))
            .map_err(Stop::Failed)?;
        is = match handed(r) {
            Handed::Stopped => Handed::NoAnswer("it was started and is stopped again".to_owned()),
            now => now,
        };
    }
    match is {
        Handed::Yes | Handed::NotThere | Handed::Stopped => Ok(()),
        Handed::No | Handed::HalfMade => {
            *stopped = true;
            stop_steps()
                .and_then(|steps| run_steps(r, &steps, say))
                .map_err(Stop::Failed)
        }
        Handed::NoAnswer(why) => Err(not_said(&why)),
    }
}

/// Refuses a run of `annex apply` on a workshop that is not handed its sockets:
/// it goes by them, and stopping the workshop would leave people unanswered
/// after a run that went well. A container that is stopped answers nobody, and
/// the apply says so itself.
pub(crate) fn refuse_unhandled<R: Runner>(r: &R) -> Result<(), Stop> {
    match handed(r) {
        Handed::Yes | Handed::NotThere | Handed::Stopped => Ok(()),
        Handed::No | Handed::HalfMade => Err(Stop::Failed(
            "the workshop is not handed its sockets, which an annex goes by. The workshop was \
             not changed: first run sudo industry workshop create, then run this again"
                .to_owned(),
        )),
        Handed::NoAnswer(why) => Err(not_said(&why)),
    }
}

fn not_said(why: &str) -> Stop {
    Stop::Failed(format!(
        "the workshop's container does not say whether the workshop has its sockets: {why}. The \
         workshop was not changed; see that its container runs, then run this again"
    ))
}

/// The stop of [`stop_unhandled`]. A container that a run left half made has no
/// unit of the workshop, and nothing to stop. What was applied is forgotten
/// first, so that the next `create`, of an earlier release too, starts it again.
fn stop_steps() -> Built<Vec<Step>> {
    let unit = format!("{UNITS}/{WORKSHOP_UNIT}");
    let stop = exec(
        "stop the workshop, which is not handed its sockets: nobody is answered until sudo \
         industry workshop create has gone through",
        &argv_owners::systemd_argv("stop", &[], WORKSHOP_UNIT),
    )?;
    let stop = unless(stop, ON, root(&["test", "!", "-e", &unit])?);
    Ok(vec![super::forget_applied()?, stop])
}
