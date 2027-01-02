//! The network fence of the workshop's container: a packet filter that lets
//! each fenced user reach the addresses and ports it needs and refuses the
//! rest, and the names those addresses go by, since a fenced user asks no
//! resolver. nft loads it at each start of the container, before what runs
//! behind it. Whether it holds is asked of the fence itself, as the user.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use port_site::sites::is_mill_user;
use provision::create::{Runner, Step, run_steps};
use provision::layout::Layout;
use provision::{Ended, MachineState, Machines, Presence, Run, Service, Target};

use crate::machine::{self, Built, root, unless};
use crate::workshop::{AGENT_USER, Put};

const ON: Service = Service::Workshop;
/// The unit that loads the fence.
pub(crate) const UNIT: &str = "industry-fence.service";
const FILE: &str = "/etc/industry-fence.nft";
/// The table of the rules, of the family inet.
const TABLE: &str = "industry_fence";
pub(crate) const HOSTS: &str = "/etc/hosts";
const PROGRAM: &str = "/usr/local/bin/industry-workshop";

/// A user behind the fence, and all it reaches over a network.
pub(crate) struct Fenced {
    pub(crate) user: String,
    pub(crate) uid: u32,
    pub(crate) to: Vec<SocketAddr>,
}

/// The rules of `users`, one chain each. The table is named before it is
/// deleted, so the file loads where there is none and over its own. Each
/// closing brace has a line of its own: nft refuses two on one.
pub(crate) fn rules(users: &[Fenced]) -> String {
    let mut out = "# Written by industry workshop create: an edit here is lost.\n\
                   table inet industry_fence {\n}\ndelete table inet industry_fence\n\
                   table inet industry_fence {\n"
        .to_owned();
    for f in users {
        out.push_str(&format!("  # {}\n  chain uid-{} {{\n", f.user, f.uid));
        for at in &f.to {
            let family = if at.is_ipv4() { "ip" } else { "ip6" };
            let (ip, port) = (at.ip(), at.port());
            out.push_str(&format!("    {family} daddr {ip} {}\n", opens(port)));
        }
        out.push_str("    counter reject\n  }\n");
    }
    out.push_str("  chain out {\n    type filter hook output priority 0; policy accept;\n");
    for Fenced { uid, .. } in users {
        out.push_str(&format!("    meta skuid {uid} jump uid-{uid}\n"));
    }
    // A packet of a socket that no file holds has no user to go by. One that
    // opens a connection is refused; the rest, the kernel's own among it,
    // goes on, as does all that a user without a chain sends.
    out.push_str(
        "    meta skuid 0-4294967295 accept\n    \
         tcp flags & (fin|syn|rst|ack) == syn counter reject\n  }\n}\n",
    );
    out
}

/// The file the fence is loaded from.
pub(crate) fn file(users: &[Fenced]) -> Put {
    written(rules(users))
}

fn written(text: String) -> Put {
    Put {
        path: FILE.to_owned(),
        owner: "root".to_owned(),
        mode: "0644",
        text,
    }
}

/// nftables in the container, alone, so that no other package is raised with
/// it, and the check that it takes the fence's rules.
pub(crate) fn nftables() -> Built<Vec<Step>> {
    let have = root(&["sh", "-c", "command -v nft"])?;
    let install = machine::apt_install("install nftables", ON, &["nftables"])?;
    Ok(vec![
        unless(machine::apt_update(ON)?, ON, have.clone()),
        unless(install, ON, have),
        takes_rules()?,
    ])
}

/// [`nftables`] ahead of an upgrade, where a workshop runs: after this the
/// upgrade replaces programs, and `workshop create` needs it then.
pub fn nftables_first<R: Runner>(r: &R, say: &mut impl FnMut(&str)) -> Result<(), String> {
    if !runs(r) {
        return Ok(());
    }
    run_steps(r, &nftables()?, say)
        .map_err(|e| format!("{e}; the workshop's network fence needs nftables"))
}

/// Whether the workshop's container runs, so that it can be asked.
pub fn runs<R: Runner>(r: &R) -> bool {
    let state = r.machines().state(&Target::Service(ON));
    matches!(state, Ok(Presence::Running))
}

/// Has the package fetched into the container's own cache, and installs
/// nothing. It ends with 0 where nft is there or the package came, and where
/// that is not clear: out of time, or apt held by another. `@SECONDS@` is the
/// time it has.
const FETCH: &str = "command -v nft >/dev/null && exit 0\n\
    out=$(timeout @SECONDS@ sh -c 'apt-get update -q; apt-get install -y -q --download-only \
    --no-install-recommends -o DPkg::Lock::Timeout=@SECONDS@ nftables' 2>&1)\n\
    code=$?; [ $code = 124 ] && exit 0\n\
    case $out in *'Could not get lock'*) exit 0;; esac\n\
    [ $code = 0 ] && exit 0\n\
    printf '%s\\n' \"$out\" | grep '^E:' | head -n 1 >&2; exit 69";

/// What [`FETCH`] ends with where the package cannot be had. No other end is
/// an answer.
const NONE_TO_HAVE: i32 = 69;

/// The time that an upgrade's check has for its questions on nftables, all of
/// them together: the release before waits 25 seconds for the whole check.
pub const NFTABLES_BOUND: Duration = Duration::from_secs(12);

/// Why the workshop cannot have nftables, where that is clear, asked before
/// an upgrade changes anything. The fetch has the whole seconds of `within`,
/// at least one. None too where no workshop runs.
pub fn nftables_unavailable<R: Runner>(r: &R, within: Duration) -> Option<String> {
    if !runs(r) {
        return None;
    }
    let fetch = FETCH.replace("@SECONDS@", &within.as_secs().max(1).to_string());
    let run = root(&["sh", "-c", &fetch]).ok()?;
    let ran = r.machines().exec(&Target::Service(ON), &run).ok()?;
    (ran.ended == Ended::Exit(NONE_TO_HAVE)).then(|| {
        format!(
            "the workshop's container cannot get the package nftables, which its network fence \
             needs (the container said {}). Nothing was changed. Run the same command again later; where it stops \
             here again, put the container's package sources right or install the package there \
             first",
            bounded::quoted(ran.said.trim())
        )
    })
}

/// Whether nft takes the rules that are its first argument. It loads none.
const LOADS: &str = "printf %s \"$1\" | nft -c -f -";

/// Rules of the shape [`rules`] writes, for no user that is there.
fn sample() -> String {
    rules(&[Fenced {
        user: "any".to_owned(),
        uid: 1,
        to: vec![SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            port_site::FRONT_PORT,
        ))],
    }])
}

/// Fails, with nft's own words, where the container's nft or its kernel does
/// not take rules of this shape. It loads none.
pub(crate) fn takes_rules() -> Built<Step> {
    let text = sample();
    let cmd = ["sh", "-c", LOADS, "sh", &text];
    let what = "check that nftables takes the rules of the network fence";
    Ok(unless(machine::in_root(what, ON, &cmd)?, ON, root(&cmd)?))
}

/// Whether the fence holds for the user who asks: the program sends one
/// packet to `refused`, which the fence lets through to no port of its own.
fn question(user: &str, refused: IpAddr) -> Built<Run> {
    let cmd = [PROGRAM, "fence", "--refused", &refused.to_string()];
    machine::as_user(user, "/", &[], &cmd)
}

/// The fence loaded from its file, now and at boot.
fn loaded() -> Built<Vec<Step>> {
    let systemd = argv_owners::systemd_argv;
    let at_boot = "load the network fence at boot";
    Ok(vec![
        machine::in_root(at_boot, ON, &systemd("enable", &[], UNIT))?,
        machine::in_root("load the network fence", ON, &systemd("restart", &[], UNIT))?,
    ])
}

/// The fence loaded, and seen to hold for each of `users`.
pub(crate) fn load(users: &[String], refused: IpAddr) -> Built<Vec<Step>> {
    let mut steps = loaded()?;
    for user in users {
        let what = format!("see the network fence hold for {user}");
        let run = question(user, refused)?;
        steps.push(machine::step(&what, ON, run, provision::STEP_BOUND)?);
    }
    Ok(steps)
}

/// How a rule ends that lets a user reach `port`.
fn opens(port: u16) -> String {
    format!("tcp dport {port} accept")
}

/// The rules `text` without those that open `port`.
fn without(text: &str, port: u16) -> String {
    let rule = opens(port);
    let kept = text.lines().filter(|line| !line.ends_with(&rule));
    kept.map(|line| format!("{line}\n")).collect()
}

/// Closes `port` of the host to every user behind the fence. Nothing listens
/// there by then, so what goes wrong is said and stops nothing: the next `create`
/// writes the fence anew, of any release. The fence is loaded again where what is
/// loaded has the port too, or is not known, whatever the file says: a run may
/// have ended between the two. No session ends by it.
pub(crate) fn shut<R: Runner>(r: &R, port: u16, say: &mut impl FnMut(&str)) {
    let done = match runs(r) {
        true => shut_now(r, port, say),
        false => Err("the workshop's container does not run".to_owned()),
    };
    if let Err(why) = done {
        say(&format!(
            "{why}, so port {port} may be open in its network fence. Nothing listens there any \
             more, and this goes on. sudo industry workshop create writes the fence anew"
        ));
    }
}

fn shut_now<R: Runner>(r: &R, port: u16, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let Some(have) = machine::read(r, ON, FILE)? else {
        return Ok(());
    };
    let rule = opens(port);
    let text = without(&have, port);
    // Root's own look at what is loaded. The users behind the fence are asked
    // nothing: each could hold up or end a question that runs as itself.
    let list = root(&["nft", "list", "table", "inet", TABLE])?;
    let is_shut = || machine::asked(r, ON, &list).is_some_and(|loaded| !loaded.contains(&rule));
    let mut steps = Vec::new();
    if text.trim_end() != have {
        steps.push(machine::put_in(ON, &written(text))?);
    }
    if steps.is_empty() && is_shut() {
        return Ok(());
    }
    steps.extend(loaded()?);
    run_steps(r, &steps, say)?;
    match is_shut() {
        true => Ok(()),
        false => Err("the network fence was loaded again and does not show it".to_owned()),
    }
}

/// Whether the fence's file lets its users reach `port` of the host. The file is
/// what each start of the container loads.
pub(crate) fn has_open<R: Runner>(r: &R, port: u16) -> Built<bool> {
    let rule = opens(port);
    let text = machine::read(r, ON, FILE)?.unwrap_or_default();
    Ok(text.lines().any(|line| line.ends_with(&rule)))
}

/// Whether the fence that is loaded now holds for each of `users`.
pub(crate) fn stands<R: Runner>(r: &R, users: &[String], refused: IpAddr) -> Built<bool> {
    for user in users {
        if !machine::holds(r, ON, &question(user, refused)?) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What the doctor says of the fence, asked as each of `users` of the
/// workshop's container: those it does not hold for, and those it was never
/// set up for, as in a workshop of a release without it, whose program knows
/// no such question. A stopped workshop is not asked.
pub fn fence_problem<R: Runner>(r: &R, users: &[String], refused: IpAddr) -> Vec<String> {
    let (mut open, mut cut, mut unset) = (Vec::new(), Vec::new(), Vec::new());
    for user in users {
        let asked = question(user, refused).and_then(|run| {
            let ran = r.machines().exec(&Target::Service(ON), &run);
            ran.map_err(|e| e.to_string())
        });
        match asked {
            Ok(ran) if ran.ended.ok() => {}
            Ok(ran) if ran.ended == Ended::Exit(NOT_THERE) => open.push(user.clone()),
            Ok(ran) if ran.ended == Ended::Exit(NOT_ASKED) => cut.push(user.clone()),
            Ok(_) => unset.push(user.clone()),
            Err(e) => open.push(format!("{user} (not asked: {e})")),
        }
    }
    // The factories' users alone answer for the chat: a host's user is not there before
    // `create` makes it.
    // Until then an earlier release's chat runs on, behind that one's fence.
    let of_before = || question(AGENT_USER, refused).is_ok_and(|run| machine::holds(r, ON, &run));
    let unset_is = if unset.iter().any(|u| is_mill_user(u)) && !of_before() {
        "is not set up yet, so the chat is not fenced and runs without it, for"
    } else {
        "is not set up yet for"
    };
    let create = "sudo industry workshop create";
    let network = "bring the network of the container workshop back";
    [
        (
            open,
            "does not hold, so nothing starts behind it, for",
            create,
        ),
        (
            cut,
            "cannot be asked without a network, so nothing starts behind it, for",
            network,
        ),
        (unset, unset_is, create),
    ]
    .into_iter()
    .filter(|(who, ..)| !who.is_empty())
    .map(|(who, what, then)| {
        let who = who.join(", ");
        format!("the workshop's network fence {what} {who}: {then}")
    })
    .collect()
}

/// What `industry-workshop fence` ends with where the fence does not hold.
const NOT_THERE: i32 = 78;
/// What it ends with where the container has no network to ask it by.
const NOT_ASKED: i32 = 75;

/// The number of `user` in the container.
pub(crate) fn uid<R: Runner>(r: &R, user: &str) -> Built<u32> {
    machine::asked(r, ON, &root(&["getent", "passwd", user])?)
        .and_then(|line| line.split(':').nth(2)?.parse().ok())
        .ok_or_else(|| format!("the container did not answer the number of its user {user}"))
}

/// The name a session of each of the workshop's factories reads its records
/// by, beside that factory's, all of them the host's front, and a line for each factory whose records are
/// elsewhere: its session does not reach them. One that is read over HTTPS has none:
/// its session goes by the forwarder, wherever its MCP server is. A name in industry's own block
/// of the container's hosts file is one of the front's, whatever address the
/// bridge had when it was written: asked for, it would answer from there.
pub(crate) fn records<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    bridge: IpAddr,
) -> (Vec<(String, String)>, Vec<String>) {
    let (mut names, mut shut) = (Vec::new(), Vec::new());
    let have = machine::read(r, ON, HOSTS).ok().flatten();
    let ours = split(have.as_deref().unwrap_or_default()).1;
    let shown = s.workshop.as_ref().map_or(&[][..], |w| &w.factories);
    for (name, f) in s.factories.iter().filter(|(n, _)| shown.contains(n)) {
        let env = std::fs::read_to_string(f.dir.join("millwright.env")).unwrap_or_default();
        let Some(url) = settings::factory_mcp_url(&env, f.domain.as_deref()) else {
            continue;
        };
        let found = port_site::name_at_the_front(&url, bridge, |host| {
            let line = |l: &&str| l.split_whitespace().nth(1) == Some(host);
            if ours.iter().any(line) {
                return vec![bridge];
            }
            let said = root(&["getent", "ahostsv4", host]).map(|run| machine::asked(r, ON, &run));
            let said = said.ok().flatten().unwrap_or_default();
            let first = said.lines().filter_map(|l| l.split_whitespace().next());
            first.filter_map(|a| a.parse().ok()).collect()
        });
        match found {
            Ok(found) => names.push((name.clone(), found)),
            Err(_) if crate::read::is_https(l, name) => {}
            Err(why) => shut.push(format!(
                "factory {name}: its session in the chat does not read the factory's records: \
                 {why}. Set MW_MCP_URL in factories/{name}/millwright.env to the factory's name \
                 on this host, http://{name}.<suffix>/mcp, and run sudo industry workshop create. \
                 A host with no names gets them first, from sudo industry init --preseed, with the \
                 answer names; else take {name} out of [workshop] factories"
            )),
        }
    }
    (names, shut)
}

/// The lines of [`records`] for the doctor.
pub fn records_shut<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    bridge: IpAddr,
) -> Vec<String> {
    records(r, l, s, bridge).1
}

const BEGIN: &str = "# industry workshop create: names behind the network fence";
const END: &str = "# end of industry's names";

/// The lines of `have`, the container's hosts file: its own, and industry's.
fn split(have: &str) -> (Vec<&str>, Vec<&str>) {
    let mut ours = false;
    have.lines().partition(|line| {
        ours |= *line == BEGIN;
        let own = !ours;
        ours &= *line != END;
        own
    })
}

/// `have` with `names` at `bridge` in a block of industry's own, in place of
/// the one that was there.
fn with_names(have: &str, bridge: IpAddr, names: &[String]) -> String {
    let own = split(have).0;
    let names: std::collections::BTreeSet<&String> = names.iter().collect();
    let mut out: String = own.iter().map(|l| format!("{l}\n")).collect();
    if !names.is_empty() {
        let names: String = names.iter().map(|n| format!("{bridge} {n}\n")).collect();
        out.push_str(&format!("{BEGIN}\n{names}{END}\n"));
    }
    out
}

fn hosts_there<R: Runner>(r: &R) -> Built<String> {
    Ok(machine::read(r, ON, HOSTS)?.unwrap_or_else(|| "127.0.0.1 localhost".to_owned()))
}

/// The container's hosts file as it stands, with `names` for industry's.
pub(crate) fn hosts_with<R: Runner>(r: &R, bridge: IpAddr, names: &[String]) -> Built<String> {
    Ok(with_names(&hosts_there(r)?, bridge, names))
}

/// The container's hosts file with `names`, where it is not so already.
pub(crate) fn hosts<R: Runner>(r: &R, bridge: IpAddr, names: &[String]) -> Built<Option<Put>> {
    let have = hosts_there(r)?;
    let text = with_names(&have, bridge, names);
    Ok((text.trim() != have).then(|| Put {
        path: HOSTS.to_owned(),
        owner: "root".to_owned(),
        mode: "0644",
        text,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`shut`] finds the lines of a port in the text that
    /// [`rules`] writes, and leaves what [`rules`] would write without it.
    #[test]
    fn a_port_is_taken_out_of_the_rules() {
        let at = |port| SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), port));
        let users = |ports: &[u16]| {
            let users = [("one", 7), ("two", 8)];
            let users = users.map(|(user, uid)| Fenced {
                user: user.to_owned(),
                uid,
                to: ports.iter().map(|p| at(*p)).collect(),
            });
            rules(&users)
        };
        let text = without(&users(&[80, 8483, 18483]), 8483);
        assert_eq!(text, users(&[80, 18483]));
    }

    /// A block of before goes with its names, and
    /// every other line stays as it was.
    #[test]
    fn the_block_is_replaced_and_the_rest_kept() {
        let at = IpAddr::from([192, 0, 2, 1]);
        let first = with_names("127.0.0.1 localhost", at, &["a.lan".to_owned()]);
        let edited = format!("{first}192.0.2.9 mine\n");
        let next = with_names(&edited, at, &["b.lan".to_owned()]);
        assert_eq!(
            next,
            format!("127.0.0.1 localhost\n192.0.2.9 mine\n{BEGIN}\n192.0.2.1 b.lan\n{END}\n")
        );
        assert_eq!(
            with_names(&next, at, &[]),
            "127.0.0.1 localhost\n192.0.2.9 mine\n"
        );
    }
}
