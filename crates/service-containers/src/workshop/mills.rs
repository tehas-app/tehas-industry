//! The users of the chat's sessions, one for each factory of `[workshop]
//! factories`: pi of a factory runs as its own user, in folders of its own,
//! started by a unit of its own on a socket of its own.
//!
//! All of it goes by the factory's identifier ([`mill_id`]).
//! A user is never deleted, so its number goes to nobody else: one whose
//! factory the chat shows no more stays, its sessions are ended, and the
//! network fence lets it reach nothing.

use port_site::sites::{is_mill_user, mill_id};
use provision::create::{Runner, Step};
use provision::{Ended, MachineState as _, Machines, STEP_BOUND, Target};

use super::{AGENT_ROOT, AGENT_USER, ON, Put, RELAY_USER, UNITS, USER, dir_of, exec, program};
use crate::machine::{self, Built, root, step, unless};

/// The memory of a factory's sessions, which the workshop reads the landing
/// page's activity from: `{mill}` as in [`SOCKET`].
pub const MEMORY: &str = "/var/lib/industry-mills/{mill}/memory/memory.db";

/// The folder of every factory's folder, root's.
pub const ROOT: &str = "/var/lib/industry-mills";
/// The folder in a mill's with its key to the factory's read interface.
const READ_KEYS: &str = "read-keys";
/// The socket the workshop asks for a session of a factory on: `{mill}` in it
/// is the factory's identifier.
pub const SOCKET: &str = "/run/industry-agent-{mill}.sock";

/// A factory of the chat, and what its sessions go by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mill {
    /// The repositories it names that another factory of the chat names too:
    /// its sessions reach none of them.
    pub unreached: Vec<String>,
    pub factory: String,
    pub id: String,
}

impl Mill {
    /// The one whose key the secret `name` is; none for another secret. A
    /// factory's name has no `_`, so the secret's name leads back to it.
    pub fn of_key(name: &str) -> Option<Mill> {
        let of = name.strip_prefix(&settings::mcp_key_env(""))?;
        Some(Mill::of(&of.to_ascii_lowercase().replace('_', "-")))
    }

    pub fn of(factory: &str) -> Mill {
        Mill {
            unreached: Vec::new(),
            factory: factory.to_owned(),
            id: mill_id(factory),
        }
    }

    /// The user its sessions run as, in no group but its own.
    pub fn user(&self) -> String {
        format!("mill-{}", self.id)
    }

    /// Its own folder, root's: everything below is in it.
    pub fn folder(&self) -> String {
        format!("{ROOT}/{}", self.id)
    }

    /// The folder of pi's key to the factory.
    pub fn keys(&self) -> String {
        format!("{}/keys", self.folder())
    }

    /// The folder of its key to the factory's read interface, its user's own.
    pub fn read_keys(&self) -> String {
        format!("{}/{READ_KEYS}", self.folder())
    }

    /// Where the unit shows the factory's settings from the clone, read only:
    /// the clone itself is the workshop's and hidden.
    pub fn settings(&self) -> String {
        format!("{}/settings", self.folder())
    }

    pub(super) fn socket(&self) -> String {
        socket(&self.user())
    }
}

/// The unit of the socket on which the sessions of `user` start.
fn socket(user: &str) -> String {
    format!("{}.socket", stem(user))
}

/// What the units of the sessions of `user` are named by.
fn stem(user: &str) -> String {
    let id = user.strip_prefix("mill-").unwrap_or(user);
    match user == AGENT_USER {
        true => "industry-agent".to_owned(),
        false => format!("industry-agent-{id}"),
    }
}

/// The factories' own, in the order the settings name them. Err: two have one
/// identifier, and so would have one user.
pub fn mills(factories: &[String]) -> Result<Vec<Mill>, String> {
    let mut out: Vec<Mill> = Vec::new();
    for factory in factories {
        let mill = Mill::of(factory);
        if let Some(other) = out.iter().find(|m| m.id == mill.id) {
            return Err(format!(
                "industry.toml: [workshop] factories: {} and {factory} have one identifier, {}, \
                 by which each has a user of its own: give one of them another name",
                other.factory, mill.id
            ));
        }
        out.push(mill);
    }
    Ok(out)
}

/// The factories of `named`, each with its repositories, that name `repo`,
/// however each spells it.
pub(super) fn who_names<'a>(named: &'a [(String, Vec<String>)], repo: &str) -> Vec<&'a str> {
    let has = |repos: &[String]| repos.iter().any(|r| r.eq_ignore_ascii_case(repo));
    let of = named.iter().filter(|(_, repos)| has(repos));
    of.map(|(factory, _)| factory.as_str()).collect()
}

/// Sets what each of `mills` cannot reach, and gives a line for each such
/// repository. An adapter host of the pinned release lets one user in beside
/// the workshop's, so it lets in none where two factories name its repository.
pub(super) fn unreached(mills: &mut [Mill], named: &[(String, Vec<String>)]) -> Vec<String> {
    let mut said: Vec<(String, String)> = Vec::new();
    for mill in mills {
        let own = named.iter().filter(|(factory, _)| *factory == mill.factory);
        for repo in own.flat_map(|(_, repos)| repos) {
            let who = who_names(named, repo);
            let key = repo.to_ascii_lowercase();
            if who.len() < 2 || mill.unreached.iter().any(|r| r.eq_ignore_ascii_case(repo)) {
                continue;
            }
            mill.unreached.push(repo.clone());
            if !said.iter().any(|(at, _)| *at == key) {
                let line = format!(
                    "{repo} is named by {}: the chat of none of them reaches it, until this \
                     industry's adapter hosts can let in several users. The workshop's own pages \
                     and buttons work on it as before",
                    who.join(" and ")
                );
                said.push((key, line));
            }
        }
    }
    said.into_iter().map(|(_, line)| line).collect()
}

/// Why `create` would refuse the settings `s` for the sake of the users that
/// each factory's sessions have, with `secrets`, the text of industry's: two of
/// the chat's factories have one identifier or one MCP key. What a session will
/// not reach goes to `say` and refuses nothing. An upgrade asks this before it
/// replaces a program, and it asks the machine nothing.
pub fn chats_refused(
    s: &settings::Settings,
    secrets: &str,
    say: &mut impl FnMut(&str),
) -> Vec<String> {
    let Some(chat) = &s.workshop else {
        return Vec::new();
    };
    let mut refused = equal_keys(secrets, &chat.factories);
    match (mills(&chat.factories), chat_repos(s)) {
        (Ok(mut mills), Ok(named)) => {
            let lines = unreached(&mut mills, &named);
            lines.iter().for_each(|line| say(line));
        }
        (mills, named) => refused.extend([mills.err(), named.err()].into_iter().flatten()),
    }
    refused
}

/// A line for each two of `factories` that have one MCP key in `secrets`, the
/// text of industry's secrets: the session of either would read the records of
/// both. The key is not in it.
pub(super) fn equal_keys(secrets: &str, factories: &[String]) -> Vec<String> {
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut out = Vec::new();
    for (factory, name) in factories.iter().map(|f| (f, settings::mcp_key_env(f))) {
        let Some(key) = settings::envfile::value_of(secrets, &name) else {
            continue;
        };
        if let Some((other, _)) = seen.iter().find(|(_, k)| *k == key) {
            out.push(format!(
                "{other} and {name} have one value, so a session of either factory would read \
                 the records of both: give {factory} a key of its own, printf '%s' \"$(openssl \
                 rand -hex 32)\" | sudo industry secrets set {name}, with --factory millwright \
                 where that layer has it, and then to the factory: sudo industry factory drain \
                 {factory}, sudo industry factory create {factory} and sudo industry factory \
                 undrain {factory}"
            ));
        }
        seen.push((name, key));
    }
    out
}

/// Each factory that `[workshop] factories` names with the repositories its
/// chat works on: its own, and those that [`settings::view::workshop_millwright_repos`] reads
/// for it. A file whose value is refused names nothing, as there.
pub(super) fn chat_repos(s: &settings::Settings) -> Result<Vec<(String, Vec<String>)>, String> {
    let shown = s.workshop.iter().flat_map(|w| w.factories.iter());
    let mut out = Vec::new();
    for (name, f) in shown.filter_map(|name| Some((name, s.factories.get(name)?))) {
        let text = std::fs::read_to_string(f.dir.join("millwright.env"))
            .map_err(|e| format!("factories/{name}/millwright.env: {e}"))?;
        let (backlog, components) =
            settings::view::millwright_repos(|key| settings::env_value(&text, key))
                .unwrap_or_default();
        let named = std::iter::once(f.repo.clone()).chain(backlog);
        out.push((name.clone(), named.chain(components).collect()));
    }
    Ok(out)
}

/// The users of sessions that the container has and that none of `mills` is:
/// of a factory that went, and the one that every factory's sessions had
/// before.
pub(super) fn gone(users: &[String], mills: &[Mill]) -> Vec<String> {
    users
        .iter()
        .filter(|name| *name == AGENT_USER || is_mill_user(name))
        .filter(|name| !mills.iter().any(|m| m.user() == **name))
        .cloned()
        .collect()
}

/// The users of the container, by name.
pub(crate) fn users<R: Runner>(r: &R) -> Built<Vec<String>> {
    let all = machine::asked(r, ON, &root(&["getent", "passwd"])?)
        .ok_or_else(|| "the container did not answer which users it has".to_owned())?;
    let names = all.lines().filter_map(|line| line.split(':').next());
    Ok(names.map(str::to_owned).collect())
}

/// Those of `users` whose sessions can still start: their socket's unit is
/// there.
pub(super) fn open<R: Runner>(r: &R, users: &[String]) -> Built<Vec<String>> {
    let mut out = Vec::new();
    for user in users {
        if machine::read(r, ON, &format!("{UNITS}/{}", socket(user)))?.is_some() {
            out.push(user.clone());
        }
    }
    Ok(out)
}

/// A folder of 0700 in the home of `user`, made by that user.
fn own_folder(user: &str, home: &str, path: &str) -> Built<Step> {
    let run = machine::as_user(
        user,
        home,
        &[("HOME", home), ("USER", user)],
        &["install", "-d", "-m", "0700", "--", path],
    )?;
    Ok(unless(
        step(&format!("make {path}"), ON, run, STEP_BOUND)?,
        ON,
        root(&["test", "-d", path])?,
    ))
}

/// A user of sessions with its home, in `folder`, and its memory's folder,
/// which the workshop reads by the folder's group: new files take that group.
pub(super) fn user_steps(user: &str, folder: &str) -> Built<Vec<Step>> {
    let home = format!("{folder}/home");
    let mut steps = vec![
        unless(
            exec(
                "make the user of a factory's sessions",
                &[
                    "useradd",
                    "--system",
                    "--user-group",
                    "--no-create-home",
                    "--home-dir",
                    &home,
                    "--shell",
                    "/usr/sbin/nologin",
                    user,
                ],
            )?,
            ON,
            root(&["id", "-u", user])?,
        ),
        dir_of("root", folder, "0755")?,
    ];
    for own in ["home", "tmp"] {
        steps.push(dir_of(user, &format!("{folder}/{own}"), "0700")?);
    }
    for own in [
        ".pi",
        ".pi/agent",
        ".config",
        ".config/millwright",
        ".local",
        ".local/share",
        ".local/share/millwright",
    ] {
        steps.push(own_folder(user, &home, &format!("{home}/{own}"))?);
    }
    steps.push(dir_of("root", &format!("{folder}/settings"), "0755")?);
    let memory = format!("{folder}/memory");
    steps.push(machine::dir_of(ON, user, USER, &memory, "2750")?);
    Ok(steps)
}

/// The folder of what the sessions of one factory are shown in the place of a
/// file that tells of them all. It is root's, and systemd lays the files over.
const SHOWN: &str = "/etc/industry-mills";

/// The two such files: which adapter host each repository has, and the names
/// that the factories' records are read by.
pub(super) const ROWS: &str = "rows.json";
pub(super) const HOSTS: &str = "hosts";

/// `text` as what the sessions of `mill` read for the file called `name`.
pub(super) fn shown_file(mill: &Mill, name: &str, text: String) -> Put {
    Put {
        path: format!("{SHOWN}/{}/{name}", mill.id),
        owner: "root".to_owned(),
        mode: "0644",
        text,
    }
}

/// Each factory's user and its folders.
pub(super) fn ground(mills: &[Mill]) -> Built<Vec<Step>> {
    let mut steps = vec![
        dir_of("root", ROOT, "0755")?,
        dir_of("root", SHOWN, "0700")?,
    ];
    for mill in mills {
        let user = mill.user();
        steps.extend(user_steps(&user, &mill.folder())?);
        steps.push(dir_of(&user, &mill.keys(), "0700")?);
        steps.push(dir_of(&user, &mill.read_keys(), "0700")?);
        steps.push(dir_of("root", &dropin(mill), "0755")?);
        let shown = format!("{SHOWN}/{}", mill.id);
        steps.push(dir_of("root", &shown, "0700")?);
    }
    Ok(steps)
}

/// Stops unless each of `mills` has a user that nobody signs in as and that
/// shares its number and its group with nobody: its sockets go by them.
pub(super) fn apart<R: Runner>(r: &R, mills: &[Mill]) -> Built<()> {
    for mill in mills {
        let sh = program::USERS_APART_SH;
        let ask = root(&["sh", "-c", sh, "apart", &mill.user(), RELAY_USER, USER])?;
        let of = format!("the user of the sessions of {}", mill.factory);
        let ran = r.machines().exec(&Target::Service(ON), &ask);
        let ran = ran.map_err(|e| format!("{of}: {e}"))?;
        if !ran.ended.ok() {
            return Err(format!("{of}: {}", ran.failure()));
        }
    }
    Ok(())
}

/// The folder of the drop-ins of a factory's unit.
fn dropin(mill: &Mill) -> String {
    format!("{UNITS}/{}@.service.d", stem(&mill.user()))
}

/// What stands in `deploy/workshop` for every factory's sessions: the file's
/// name after the factory's own, and its text.
const FILES: [(&str, &str); 3] = [
    (
        ".socket",
        include_str!("../../../../deploy/workshop/industry-agent.socket"),
    ),
    (
        "@.service",
        include_str!("../../../../deploy/workshop/industry-agent@.service"),
    ),
    (
        "@.service.d/zzzz-agent.conf",
        include_str!("../../../../deploy/workshop/zzzz-agent.conf"),
    ),
];

/// The units of `mill`'s sessions, as (file name, text). `clone` is the
/// folder with `industry.toml` in the container's clone, of which a session
/// is shown its own factory's settings; a folder that is not there stops no
/// session. `fill` fills what is one for the whole container.
pub(super) fn units(
    mill: &Mill,
    clone: &str,
    fill: impl Fn(&str) -> String,
) -> Vec<(String, String)> {
    let (stem, factory) = (stem(&mill.user()), &mill.factory);
    let unreached: String = mill
        .unreached
        .iter()
        .map(|repo| format!(" --unreached {repo}"))
        .collect();
    let own = |text: &str| {
        fill(
            &text
                .replace("@MILL_FOLDER@", &mill.folder())
                .replace("@MILL_USER@", &mill.user())
                .replace("@SHOWN@", &format!("{SHOWN}/{}", mill.id))
                .replace("@ROWS@", super::ADAPTER_ROWS)
                .replace("@READS@", crate::read::IN_CONTAINER)
                .replace("@READ_RECORD@", &crate::read::record_shown(factory))
                .replace("@HOSTS@", crate::fence::HOSTS)
                .replace("@FACTORY@", factory)
                .replace("@UNREACHED@", &unreached)
                .replace("@AGENT_SOCKET@", &SOCKET.replace("{mill}", &mill.id)),
        )
    };
    let files = FILES
        .iter()
        .map(|(name, text)| (format!("{stem}{name}"), own(text)));
    let shown = format!(
        "# Written by industry workshop create: the settings of the one factory whose\n\
         # sessions this unit starts. An edit here is lost.\n[Service]\n\
         BindReadOnlyPaths=-{clone}/factories/{factory}:{}/{factory}\n",
        mill.settings()
    );
    files
        .chain([(format!("{stem}@.service.d/settings.conf"), shown)])
        .collect()
}

/// What each session reads that is its own: pi's models, the key to its
/// factory out of `secrets`, the one secret it is given, and the file by which
/// the skill's scripts find that key and the factory's settings.
pub(super) fn puts(mills: &[Mill], models: &str, secrets: &[(String, String)]) -> Vec<Put> {
    let of = |mill: &Mill| {
        let (f, key) = (&mill.factory, settings::mcp_key_env(&mill.factory));
        let value = secrets.iter().find(|(name, _)| *name == key);
        let own = |at: &str, text: String| Put {
            path: format!("{}/{at}", mill.folder()),
            owner: mill.user(),
            mode: "0600",
            text,
        };
        [
            Some(own("home/.pi/agent/models.json", models.to_owned())),
            Some(own(
                &format!("home/.config/millwright/{f}.env"),
                super::agent_factory_env(f, &mill.settings(), &mill.keys()),
            )),
            value.map(|(_, v)| own(&format!("keys/{key}"), format!("{}\n", v.trim_end()))),
        ]
    };
    mills.iter().flat_map(of).flatten().collect()
}

/// No session of `users` runs any more or can start: the socket is shut first,
/// since one that listens would start the next. Its unit goes last, by which
/// [`open`] knows a run that was cut. Before the network fence is loaded, which lets
/// these users reach nothing.
pub(super) fn shut(users: &[String]) -> Built<Vec<Step>> {
    let mut steps = Vec::new();
    for user in users {
        let (socket, stem) = (socket(user), stem(user));
        let unit = format!("{UNITS}/{stem}@.service");
        let (dropins, last) = (format!("{unit}.d"), format!("{UNITS}/{socket}"));
        steps.extend([
            exec(
                &format!("listen for no session of {user}"),
                &argv_owners::systemd_argv("disable", &["--now"], &socket),
            )?,
            exec(
                &format!("end the sessions of {user}"),
                &argv_owners::systemd_argv("stop", &[], &format!("{stem}@*.service")),
            )?,
            exec(
                &format!("take away the units of {user}"),
                &["rm", "-rf", "--", &unit, &dropins, &last],
            )?,
        ]);
    }
    Ok(steps)
}

/// The keys that `users` read their factories' records by, taken away.
pub(super) fn keys_out(users: &[String]) -> Built<Vec<Step>> {
    let out = |user: &String| {
        let folder = match user.strip_prefix("mill-") {
            Some(id) => format!("{ROOT}/{id}"),
            None => AGENT_ROOT.to_owned(),
        };
        exec(
            &format!("take away the keys of {user}"),
            &["rm", "-rf", "--", &format!("{folder}/keys")],
        )
    };
    users.iter().map(out).collect()
}

/// Gives factory `$1` its part of the memory in `$2` that every session wrote
/// before, over the folder `$3`, for the memory in `$5`, that of the user
/// `$4`. Each user opens its own files alone, and root none; either end that
/// fails fails it.
pub const PART_SH: &str = "set -eu; set -o pipefail; umask 027; cd /; \
    m=/usr/local/bin/industry-millwright; \
    runuser -u workshop-agent -- \"$m\" memory-part give \"$1\" \"$2\" \"$3\" | \
    runuser -u \"$4\" -- \"$m\" memory-part take \"$1\" \"$5\"";

/// What the step says that gives `mill` its part of the memory of before.
fn takes_its_part(mill: &Mill) -> String {
    format!("{}: take its part of the memory of before", mill.factory)
}

/// What a person runs on the host to put the `memory.db` of `folder` aside, as
/// `user`, whose folder it is. Root touches nothing in it: a session of that user
/// may be at work there, and what it puts in the way leads to nothing that is not
/// its own. The time in the folder's name lets it be done a second time.
fn put_aside(user: &str, folder: &str) -> String {
    format!(
        "sudo incus exec {} -- runuser -u {user} -- sh -c 'cd {folder} && \
         d=aside-$(date +%s) && mkdir $d && mv memory.db* $d/'",
        ON.name()
    )
}

/// Which chats start after a run that stopped once the units were written and
/// before the workshop did. On the first run the socket of before is gone by
/// then, and the workshop that runs asks on no other.
const WHICH_START: &str = "on the first run no chat starts until a run goes through; on a later \
     one the chats that could start still do";

/// `why` the run stopped after the factories' sockets and before the workshop's
/// stop, with what it means for the chats.
pub(super) fn before_the_stop(why: &str) -> String {
    format!("{why}; {WHICH_START}")
}

/// `why` the run stopped, with what it means and what to do where a factory
/// did not get its part. The file is a person's to put
/// aside, since its holds go with it.
pub(super) fn no_chat_yet(mills: &[Mill], why: String) -> String {
    let Some(mill) = mills.iter().find(|m| why.starts_with(&takes_its_part(m))) else {
        return why;
    };
    let (before, own) = (super::AGENT_MEMORY_DIR, format!("{}/memory", mill.folder()));
    format!(
        "{why}: {WHICH_START}. If the lines before say that {before}/memory.db does not read, put \
         it aside, which keeps it, while no industry upgrade or workshop create runs: {}. If it \
         is {own}/memory.db: {}. Then run sudo industry workshop create again: the chats begin without what is in that file, the holds \
         in it too",
        put_aside(AGENT_USER, before),
        put_aside(&mill.user(), &own),
    )
}

/// The chats of `factories` that cannot start, and those of which that is not
/// known, a line each: nothing listens for their sessions, as a run of `create`
/// that was cut leaves them, or their agent sees the processes of other users
/// and refuses. A workshop that is stopped is not asked. One of an earlier
/// release has the one socket of before, on which every chat starts.
pub fn chats_shut<R: Runner>(r: &R, factories: &[String]) -> Vec<String> {
    let unknown = |factory: &String, why: &str| {
        format!("whether the chat of {factory} can start is not known: {why}")
    };
    match r.machines().state(&Target::Service(ON)) {
        Ok(provision::Presence::Running) => {}
        Ok(_) => return Vec::new(),
        Err(e) => {
            let why = e.to_string();
            return factories.iter().map(|f| unknown(f, &why)).collect();
        }
    }
    let shut = |factory: &String| match listens(r, &Mill::of(factory).user()) {
        Ok(true) => match hides_others(r, &Mill::of(factory)) {
            Ok(None) => None,
            // The cure is said here, as the quoted line may be cut before its own.
            Ok(Some(why)) => Some(format!(
                "the chat of {factory} cannot start, and its agent says {why}: sudo industry \
                 workshop create; where that does not help, the container needs systemd 247 and \
                 a kernel 5.8, or later ones"
            )),
            Err(why) => Some(unknown(factory, &why)),
        },
        Ok(false) => Some(format!(
            "the chat of {factory} cannot start: sudo industry workshop create"
        )),
        Err(why) => Some(unknown(factory, &why)),
    };
    let out: Vec<String> = factories.iter().filter_map(shut).collect();
    if !out.is_empty() && listens(r, AGENT_USER) == Ok(true) {
        return Vec::new();
    }
    out
}

/// Why the agent of `mill` starts no session for what it sees of other users, in
/// its own words, quoted, or None where that is hidden from it. The agent is
/// asked on its socket, so its own unit answers and not what a file says of it.
fn hides_others<R: Runner>(r: &R, mill: &Mill) -> Built<Option<String>> {
    let at = SOCKET.replace("{mill}", &mill.id);
    let ask = ["/usr/local/bin/industry-workshop", "look", "--socket", &at];
    let run = machine::as_user(USER, "/", &[], &ask)?;
    let ran = r.machines().exec(&Target::Service(ON), &run);
    let ran = ran.map_err(|e| e.to_string())?;
    match ran.ended {
        Ended::Exit(0) => Ok(None),
        Ended::Exit(77) => {
            let why = program::quoted(&ran.stdout);
            Ok(Some(why.unwrap_or_else(|| "nothing".to_owned())))
        }
        _ => Err(ran.failure()),
    }
}

/// Whether systemd listens for the sessions of `user`.
fn listens<R: Runner>(r: &R, user: &str) -> Built<bool> {
    let unit = socket(user);
    let ask = argv_owners::systemd_argv("is-active", &["--quiet"], &unit);
    let ran = r.machines().exec(&Target::Service(ON), &root(&ask)?);
    let ran = ran.map_err(|e| e.to_string())?;
    match ran.ended {
        Ended::Exit(0) => Ok(true),
        // Not active, and no such unit.
        Ended::Exit(3 | 4) => Ok(false),
        _ => Err(ran.failure()),
    }
}

/// Those of `mills` for whose sessions nothing listens.
pub(super) fn deaf<R: Runner>(r: &R, mills: &[Mill]) -> Built<Vec<Mill>> {
    let mut out = Vec::new();
    for mill in mills {
        let listens = listens(r, &mill.user()).map_err(|why| {
            let factory = &mill.factory;
            format!("whether the chat of {factory} listens for its sessions is not known: {why}")
        })?;
        if !listens {
            out.push(mill.clone());
        }
    }
    Ok(out)
}

/// Each factory's part of the memory of before, while no session runs. Asked
/// at every run: after a way back to an earlier release it adds the holds that
/// were set there.
pub(super) fn parts(mills: &[Mill]) -> Built<Vec<Step>> {
    let of = |mill: &Mill| {
        exec(
            &takes_its_part(mill),
            &[
                "bash",
                "-c",
                PART_SH,
                "part",
                &mill.factory,
                super::AGENT_MEMORY_DIR,
                &format!("{AGENT_ROOT}/tmp"),
                &mill.user(),
                &format!("{}/memory", mill.folder()),
            ],
        )
    };
    mills.iter().map(of).collect()
}

/// Each factory's sessions start from now on, with what was written.
pub(super) fn listen(mills: &[Mill]) -> Built<Vec<Step>> {
    let mut steps = Vec::new();
    for mill in mills {
        for (verb, what) in [
            ("enable", "listen for its sessions at boot"),
            ("restart", "listen for its sessions with what was written"),
        ] {
            steps.push(exec(
                &format!("{}: {what}", mill.factory),
                &argv_owners::systemd_argv(verb, &[], &mill.socket()),
            )?);
        }
    }
    Ok(steps)
}

/// The holds that stand for `mill`, each in quotes: a session wrote them, and
/// they go to a person's terminal. Its own user reads them.
pub(super) fn holds<R: Runner>(r: &R, mill: &Mill) -> Built<Vec<String>> {
    let memory = format!("{}/memory", mill.folder());
    let there = root(&["test", "-d", &memory])?;
    let holds = [
        "/usr/local/bin/industry-millwright",
        "memory-part",
        "holds",
        &memory,
    ];
    let ask = machine::as_user(&mill.user(), "/", &[], &holds)?;
    let ran = |ask| {
        let ran = r.machines().exec(&Target::Service(ON), ask);
        ran.map_err(|e| e.to_string())
    };
    if !ran(&there)?.ended.ok() {
        return Ok(Vec::new());
    }
    let ran = ran(&ask)?;
    if !ran.ended.ok() {
        return Err(ran.failure());
    }
    let lines = ran.stdout.split(|b| *b == b'\n');
    Ok(lines.filter_map(program::quoted).collect())
}
