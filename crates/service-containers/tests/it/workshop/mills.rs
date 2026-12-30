//! One user for each factory's sessions: what `create` makes for each, and
//! what a session of one factory finds of another. The two factories are
//! acme-web and acme-api, and each law is asked of both.

use super::rows::{
    API, BACKLOG, SETTINGS, WEB, after, first, id, millwright_says, next, pin, pin_is, rows_world,
};
use super::*;
use crate::program::{RUNS_THE_REST, pasted, stand_ins};

/// A factory of [`rows_world`], and what its sessions go by: the first eight
/// hex digits of the SHA-256 of `mill/<factory>`, as a row goes by its own.
struct Mill {
    factory: &'static str,
    id: &'static str,
    uid: u32,
    repository: &'static str,
    key: &'static str,
}

const MILLS: [Mill; 2] = [
    Mill {
        factory: "acme-web",
        id: "96de3724",
        uid: 3001,
        repository: WEB,
        key: "INDUSTRY_MCP_KEY_ACME_WEB",
    },
    Mill {
        factory: "acme-api",
        id: "e3ac557f",
        uid: 3002,
        repository: API,
        key: "INDUSTRY_MCP_KEY_ACME_API",
    },
];

/// The step that loads the network fence.
const LOAD: &str = "systemctl restart industry-fence.service";
/// The step that starts the workshop with what was written.
const STARTS: &str = "systemctl restart industry-workshop.service";
const UNITS: &str = "/etc/systemd/system";
/// The one user, and the folders, of every session before.
const BEFORE: &str = "workshop-agent";
const FOLDERS_BEFORE: &str = "/var/lib/industry-workshop-agent";

impl Mill {
    fn user(&self) -> String {
        format!("mill-{}", self.id)
    }

    fn folder(&self) -> String {
        format!("/var/lib/industry-mills/{}", self.id)
    }

    fn unit(&self) -> String {
        format!("{UNITS}/industry-agent-{}@.service", self.id)
    }

    /// What the container answers of the user.
    fn there(&self, f: &Fake) {
        let (user, uid, home) = (self.user(), self.uid, self.folder());
        let row = format!("{user}:x:{uid}:{uid}::{home}/home:/usr/sbin/nologin\n");
        f.answer(&[&format!("getent passwd {user}")], 0, &row);
    }
}

/// `f` with both users answered for, each alone and among all.
fn with_users(f: Fake) -> Fake {
    MILLS.iter().for_each(|m| m.there(&f));
    let mut all = "root:x:0:0:root:/root:/bin/bash\n\
                   millwright:x:990:990::/nonexistent:/bin/bash\n\
                   workshop-agent:x:991:991::/nonexistent:/usr/sbin/nologin\n"
        .to_owned();
    for m in &MILLS {
        let (user, uid, home) = (m.user(), m.uid, m.folder());
        all.push_str(&format!(
            "{user}:x:{uid}:{uid}::{home}/home:/usr/sbin/nologin\n"
        ));
    }
    f.answer(&["getent passwd"], 0, &all);
    f
}

/// The factories the chat shows, from now on.
fn shown(w: &World, factories: &[&str]) {
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let list = |l: &str| l.starts_with("factories = [\"acme-web\"");
    let line = text.lines().find(|l| list(l)).unwrap();
    std::fs::write(
        &toml,
        text.replace(line, &format!("factories = {factories:?}")),
    )
    .unwrap();
}

/// A factory `name` as acme-api is one, with an MCP key of its own.
fn also(w: &World, name: &str) {
    let (api, at) = (
        w.repo.join("factories/acme-api"),
        w.repo.join(format!("factories/{name}")),
    );
    copy(&api, &at);
    for file in ["instance.env", "millwright.env"] {
        let text = std::fs::read_to_string(at.join(file)).unwrap();
        std::fs::write(at.join(file), text.replace("acme-api", name)).unwrap();
    }
    secret(
        w,
        &settings::mcp_key_env(name),
        &format!("{MCP_KEY}-{name}"),
    );
}

/// One more secret of the host's.
fn secret(w: &World, name: &str, value: &str) {
    let at = w.secrets.join("industry.env");
    let text = std::fs::read_to_string(&at).unwrap();
    write_mode(&at, &format!("{text}{name}={value}\n"), 0o600);
}

/// The rules of the network fence for `uid`.
fn chain(f: &Fake, uid: u32) -> Vec<String> {
    let text = f.input_of("/etc/industry-fence.nft").unwrap();
    let jump = format!("meta skuid {uid} jump uid-{uid}\n");
    assert!(text.contains(&jump), "{uid} has no chain: {text}");
    let head = format!("chain uid-{uid} {{");
    let after = text.lines().map(str::trim).skip_while(|l| *l != head);
    let own = after.skip(1).take_while(|l| *l != "}");
    own.map(str::to_owned).collect()
}

/// The place in `ran` of a step with every one of `parts`.
fn step(ran: &[String], parts: &[&str]) -> usize {
    let at = ran.iter().position(|l| parts.iter().all(|p| l.contains(p)));
    at.unwrap_or_else(|| panic!("no step with {parts:?} in {ran:#?}"))
}

/// A first run on a host with no container.
fn made_anew(w: &World) -> Fake {
    let f = with_users(first(w));
    run(&f, w).unwrap();
    f
}

/// The lines of the file `path` that `f` wrote.
fn lines(f: &Fake, path: &str) -> Vec<String> {
    let text = f.input_of(&format!("put workshop:{path} "));
    let text = text.unwrap_or_else(|| panic!("{path} was not written"));
    text.lines().map(str::to_owned).collect()
}

/// Every word that `unit` gives the setting `key`, over all its lines.
fn words(unit: &[String], key: &str) -> Vec<String> {
    let values = unit.iter().filter_map(|l| l.strip_prefix(key));
    values
        .flat_map(|v| v.split_whitespace())
        .map(str::to_owned)
        .collect()
}

/// The adapter host's unit of `repository`.
fn adapter(f: &Fake, repository: &str) -> Vec<String> {
    let unit = format!("{UNITS}/industry-adapter@{}.service", id(repository));
    lines(f, &unit)
}

/// The uids whose sessions the adapter host of `repository` lets in.
fn let_in(f: &Fake, repository: &str) -> Vec<String> {
    words(
        &adapter(f, repository),
        "Environment=TEHAS_ADAPTER_AGENT_UID=",
    )
}

/// A session runs as its factory's user, in that user's folders, and its unit
/// names nothing of another factory's. The folders are that user's alone, but
/// the memory's, which the workshop reads by its group.
#[test]
fn a_session_has_the_user_and_the_folders_of_its_own_factory() {
    let w = rows_world();
    let f = made_anew(&w);
    let ran = f.ran();
    for (mill, other) in [(&MILLS[0], &MILLS[1]), (&MILLS[1], &MILLS[0])] {
        let (user, at) = (mill.user(), mill.folder());
        let unit = lines(&f, &mill.unit());
        assert_eq!(words(&unit, "User="), [&*user]);
        assert_eq!(words(&unit, "Group="), [&*user]);
        assert_eq!(words(&unit, "ReadWritePaths="), [&*at]);
        let start = words(&unit, "ExecStart=");
        for (flag, folder) in [
            ("--home", "home"),
            ("--scratch", "tmp"),
            ("--keys", "keys"),
            ("--read-keys", "read-keys"),
            ("--memory", "memory/memory.db"),
        ] {
            let given = start.iter().skip_while(|w| *w != flag).nth(1);
            assert_eq!(given, Some(&format!("{at}/{folder}")), "{flag}");
        }
        for path in [
            mill.unit(),
            format!("{}.d/settings.conf", mill.unit()),
            format!("{UNITS}/industry-agent-{}.socket", mill.id),
        ] {
            let text = lines(&f, &path).join("\n");
            for foreign in [other.id, other.factory, BEFORE] {
                let named = text.replace(&format!("-{FOLDERS_BEFORE}"), "");
                assert!(!named.contains(foreign), "{path}: {foreign}: {text}");
            }
        }
        // Of all the records' folder the unit shows the one of its own factory.
        let records = start.iter().skip_while(|w| *w != "--read-records").nth(1);
        let records = records.expect("the records").clone();
        assert_eq!(
            words(&unit, "TemporaryFileSystem=").last(),
            Some(&"/var/lib/industry-read:ro".to_owned())
        );
        let shown = words(&unit, "BindReadOnlyPaths=");
        let shown: Vec<_> = shown
            .iter()
            .filter(|w| w.contains("industry-read/"))
            .collect();
        assert_eq!(shown, [&format!("-{records}/{}", mill.factory)]);
        for own in ["home", "tmp", "keys", "read-keys"] {
            let made = format!("install -d -m 0700 -o {user} -g {user} {at}/{own}");
            position(&ran, &made);
        }
        let memory = format!("install -d -m 2750 -o {user} -g millwright {at}/memory");
        position(&ran, &memory);
        for path in [mill.unit(), format!("{}.d/zzzz-agent.conf", mill.unit())] {
            let more = words(&lines(&f, &path), "SupplementaryGroups=");
            assert!(more.is_empty(), "{path}: {more:?}");
        }
        // The container is asked: the user is in its own group alone.
        step(&f.every_line(), &["id -Gn", &user]);
    }
}

/// A session sees the settings of its own factory, and of no other.
#[test]
fn a_session_is_shown_the_settings_of_its_own_factory_alone() {
    let w = rows_world();
    let f = made_anew(&w);
    for mill in &MILLS {
        let shown = lines(&f, &format!("{}.d/settings.conf", mill.unit()));
        let from = "/var/lib/industry-workshop/settings/factories";
        let (name, at) = (mill.factory, mill.folder());
        assert_eq!(
            words(&shown, "BindReadOnlyPaths="),
            [format!("-{from}/{name}:{at}/settings/{name}")]
        );
    }
}

/// No session sees another's processes, gains a privilege or makes a
/// namespace, also where an image's drop-in says otherwise, and none sees the
/// folders of before.
#[test]
fn each_session_stands_behind_every_fence_of_its_unit() {
    let w = rows_world();
    let f = made_anew(&w);
    for mill in &MILLS {
        let unit = lines(&f, &mill.unit());
        let again = lines(&f, &format!("{}.d/zzzz-agent.conf", mill.unit()));
        for line in [
            "ProtectProc=invisible",
            "NoNewPrivileges=yes",
            "RestrictNamespaces=yes",
        ] {
            assert!(unit.iter().any(|l| l == line), "{line}: {unit:#?}");
            assert!(again.iter().any(|l| l == line), "{line}: {again:#?}");
        }
        // An agent that refuses is not started again until somebody asks.
        let restarts = |l: &String| l.starts_with("Restart");
        assert!(!unit.iter().chain(&again).any(restarts), "{unit:#?}");
        for line in ["PrivateTmp=yes", "ProtectSystem=strict", "UMask=0027"] {
            assert!(unit.iter().any(|l| l == line), "{line}: {unit:#?}");
        }
        let hidden = words(&unit, "InaccessiblePaths=");
        let before = format!("-{FOLDERS_BEFORE}");
        assert!(hidden.contains(&before), "{hidden:?}");
    }
}

/// The key a factory's records are read by is in two files: the workshop's
/// and that of the factory's own user.
#[test]
fn the_key_of_a_factorys_records_is_given_to_its_own_user_alone() {
    let w = rows_world();
    let f = made_anew(&w);
    for mill in &MILLS {
        let (user, at, key) = (mill.user(), mill.folder(), mill.key);
        let ran = f.ran();
        let puts = ran.iter().filter_map(|l| {
            let (path, rest) = l.strip_prefix("put workshop:")?.split_once(' ')?;
            path.ends_with(key).then(|| format!("{path} {rest}"))
        });
        let mut puts: Vec<String> = puts.collect();
        puts.sort();
        let mut want = [
            format!("{at}/keys/{key} {user}:{user} 0600"),
            format!("/var/lib/industry-workshop/secrets/{key} millwright:millwright 0600"),
        ];
        want.sort();
        assert_eq!(puts, want);
    }
}

/// With one key for two factories either session would read both records.
#[test]
fn two_factories_with_one_key_are_refused_before_any_step() {
    let w = rows_world();
    let secrets = w.secrets.join("industry.env");
    let text = std::fs::read_to_string(&secrets).unwrap();
    let one = text.replace(&format!("{MCP_KEY}-api"), MCP_KEY);
    assert_ne!(one, text);
    write_mode(&secrets, &one, 0o600);
    let f = with_users(first(&w));
    let Err(Stop::Settings(why)) = run(&f, &w) else {
        panic!("one key for two factories was taken");
    };
    assert!(MILLS.iter().all(|m| why.contains(m.key)), "{why}");
    assert!(!why.contains(MCP_KEY), "the key is shown");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

/// The adapter host of a repository lets in the sessions of the one factory
/// that names it.
#[test]
fn a_repository_lets_in_the_sessions_of_its_own_factory_alone() {
    let w = rows_world();
    millwright_says(&w, "MW_BACKLOG=acme/backlog\n", "");
    let f = with_users(first(&w));
    pin_is(&f, BACKLOG, &pin('1'));
    run(&f, &w).unwrap();
    for mill in &MILLS {
        let uids = let_in(&f, mill.repository);
        assert_eq!(uids, [mill.uid.to_string()], "{}", mill.repository);
    }
    assert_eq!(let_in(&f, BACKLOG), [MILLS[0].uid.to_string()]);
}

/// The pinned adapter host takes one number, so a repository of two factories
/// has no agent's socket, however each spells it, and the run says which. Its
/// host serves the workshop as before.
#[test]
fn a_repository_of_two_factories_lets_in_no_session_and_the_run_says_so() {
    let w = rows_world();
    millwright_says(
        &w,
        "MW_BACKLOG=acme/backlog\n",
        "MW_BACKLOG=Acme/Backlog\nMW_COMPONENTS=web=example-org/acme-web\n",
    );
    let f = with_users(first(&w));
    pin_is(&f, BACKLOG, &pin('1'));
    let said = run(&f, &w).unwrap();
    for repository in [BACKLOG, WEB] {
        let unit = adapter(&f, repository);
        for none in ["AGENT_UID", "/agent", "TEHAS_ADAPTER_FOR"] {
            assert!(!unit.iter().any(|l| l.contains(none)), "{none}: {unit:#?}");
        }
        assert!(unit.contains(&"Environment=TEHAS_ADAPTER_LOGIN_UID=990".to_owned()));
        let names = |l: &&String| {
            let l = l.to_lowercase();
            l.contains(repository) && MILLS.iter().all(|m| l.contains(m.factory))
        };
        assert!(said.iter().any(|l| names(&l)), "{repository}: {said:#?}");
    }
    assert_eq!(let_in(&f, API), [MILLS[1].uid.to_string()]);
}

/// The folder of a socket that is there with another group, as an earlier
/// release made it, is set right; one of a repository that no factory has for
/// itself goes, with the socket an earlier run's host left in it.
#[test]
fn the_folder_of_a_repositorys_socket_is_its_factorys_or_not_there() {
    let w = rows_world();
    millwright_says(&w, "MW_COMPONENTS=api=example-org/acme-api\n", "");
    let f = with_users(first(&w));
    let stands = |repository: &str| format!("/var/lib/tehas/{}/agent", id(repository));
    f.answer(&["sh -c test", &stands(WEB)], 1, "");
    f.answer(&["sh -c test", &stands(API)], 1, "");
    run(&f, &w).unwrap();
    let ran = f.ran();
    let (user, mill) = (format!("tehas-ad-{}", id(WEB)), MILLS[0].user());
    let set = format!("install -d -m 0710 -o {user} -g {mill} {}", stands(WEB));
    let gone = format!("rm -rf -- {}", stands(API));
    let host = |r: &str| format!("systemctl enable --now industry-adapter@{}", id(r));
    assert!(position(&ran, &set) < position(&ran, &host(WEB)));
    assert!(position(&ran, &gone) < position(&ran, &host(API)));
}

/// The steps on a real folder: one that 2.2.3 made, open to all and of another
/// group, gets the owner, the group and the mode of this release, and the next
/// run finds it so. The names in the container stand for this test's own.
#[test]
fn a_folder_of_an_earlier_release_gets_this_ones_group_and_mode() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let said = |args: &[&str]| {
        let out = std::process::Command::new("id")
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let (me, mine) = (said(&["-un"]), said(&["-gn"]));
    let my_group: u32 = said(&["-g"]).parse().unwrap();
    let dir = testing::TestDir::new("agent-folder-up");
    let real = dir.path().join("agent");
    std::fs::create_dir(&real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o711)).unwrap();
    let other = said(&["-G"]).split(' ').find_map(|g| {
        let g: u32 = g.parse().ok()?;
        (g != my_group).then_some(g)
    });
    if let Some(other) = other {
        std::os::unix::fs::chown(&real, None, Some(other)).unwrap();
    }

    let w = rows_world();
    let at = format!("/var/lib/tehas/{}/agent", id(WEB));
    let (user, mill) = (format!("tehas-ad-{}", id(WEB)), MILLS[0].user());
    let makes = format!("install -d -m 0710 -o {user} -g {mill} {at}");
    for again in [false, true] {
        let f = with_users(first(&w));
        let (at, user, mill) = (at.clone(), user.clone(), mill.clone());
        let (me, mine, there) = (me.clone(), mine.clone(), real.display().to_string());
        f.port().guest(move |_, run, _, _| {
            let args = run.cmd.args();
            if !args.contains(&at) {
                return None;
            }
            let args = args.iter().map(|a| {
                let a = a.replace(&at, &there);
                a.replace(&user, &me).replace(&mill, &mine)
            });
            let out = std::process::Command::new(run.cmd.program())
                .args(args)
                .output()
                .unwrap();
            Some(provision::Ran {
                ended: provision::Ended::Exit(out.status.code().unwrap()),
                stdout: out.stdout,
                said: String::from_utf8(out.stderr).unwrap(),
            })
        });
        run(&f, &w).unwrap();
        let there = std::fs::metadata(&real).unwrap();
        assert_eq!(there.permissions().mode() & 0o7777, 0o710);
        assert_eq!(there.gid(), my_group);
        let made = f.ran().iter().any(|l| l.contains(&makes));
        assert_eq!(made, !again, "{:#?}", f.ran());
    }
}

/// Where a factory does not get its part of the memory of before, the run says
/// which chats start, and how a person puts a file that does not read aside: as
/// the user whose folder it is, for the memory of before and for the factory's
/// own, as `deploy/README.md` has it too. Those very words, run, keep the file
/// and never write over one put aside before.
#[test]
fn a_memory_that_does_not_read_can_be_put_aside_by_hand() {
    let readme = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/README.md"
    ))
    .unwrap();
    let w = rows_world();
    for mill in &MILLS {
        let f = with_users(first(&w));
        f.fail(&format!("part {} ", mill.factory));
        let Err(Stop::Failed(why)) = run(&f, &w) else {
            panic!("{}: the run did not stop", mill.factory);
        };
        for word in [
            "on the first run no chat starts until a run goes through",
            "on a later one the chats that could start still do",
            "while no industry upgrade or workshop create runs",
            "sudo industry workshop create",
        ] {
            assert!(why.contains(word), "{word}: {why}");
        }
        let own = format!("{}/memory", mill.folder());
        let before = format!("{FOLDERS_BEFORE}/memory");
        let commands = why.matches(" exec workshop -- ").count();
        assert_eq!(commands, 2, "{why}");
        for (user, folder) in [(BEFORE.to_owned(), before), (mill.user(), own)] {
            let head = format!("runuser -u {user} -- sh -c '");
            let (_, script) = why
                .split_once(&head)
                .unwrap_or_else(|| panic!("{head}: {why}"));
            let (script, _) = script.split_once('\'').unwrap();
            assert!(script.starts_with(&format!("cd {folder} && ")), "{script}");
            let line = format!("{head}{script}'");
            let shown = format!(" exec workshop -- {line}").replace(mill.id, "<id>");
            assert!(readme.lines().any(|l| l.ends_with(&shown)), "{shown}");

            let dir = testing::TestDir::new("memory-aside");
            let memory = dir.path().join("memory");
            std::fs::create_dir(&memory).unwrap();
            let clock = dir.path().join("clock");
            let path = stand_ins(
                &dir.path().join("bin"),
                &[
                    ("runuser", RUNS_THE_REST.to_owned()),
                    ("date", format!("cat '{}'", clock.display())),
                ],
            );
            let line = line.replace(&folder, &memory.display().to_string());
            let put_aside = |text: &str, at: &str| {
                std::fs::write(&clock, at).unwrap();
                for name in ["memory.db", "memory.db-journal"] {
                    std::fs::write(memory.join(name), text).unwrap();
                }
                pasted(&line, &path).status.success()
            };
            let kept = |at: &str| {
                let at = memory.join(format!("aside-{at}"));
                assert!(at.join("memory.db-journal").exists());
                std::fs::read_to_string(at.join("memory.db")).unwrap()
            };
            assert!(put_aside("one", "17"));
            assert!(!memory.join("memory.db").exists());
            assert!(!put_aside("in the same second", "17"));
            assert!(put_aside("another", "18"));
            assert_eq!((kept("17"), kept("18")), ("one".into(), "another".into()));
        }
    }
    let f = with_users(first(&w));
    f.fail(LOAD);
    let Err(Stop::Failed(why)) = run(&f, &w) else {
        panic!("the run did not stop");
    };
    assert!(!why.contains("aside"), "{why}");
}

/// The steps of root that name a folder `theirs`, which sessions write in. Each
/// such folder is an entry of a folder of root's, so what root does to the
/// folder itself meets that folder.
fn root_may(run: &provision::Run, theirs: &[String]) -> bool {
    let args: Vec<&str> = run.cmd.args().iter().map(String::as_str).collect();
    let is_theirs = |at: &str| theirs.iter().any(|t| t == at);
    match (run.cmd.program(), &args[..]) {
        // Whether something is there, and under which names: that changes
        // nothing.
        ("test", _) => true,
        ("sh", ["-c", ask, ..]) => *ask == IS_THERE || *ask == NAMES,
        // Its home is a word in the list of users.
        ("useradd", _) => true,
        // Makes the folder itself.
        ("install", ["-d", "-m", _, "-o", _, "-g", _, at]) => is_theirs(at),
        // Takes the folder itself away, and follows no link in it.
        ("rm", ["-rf", "--", at]) => is_theirs(at) && at.ends_with("/keys"),
        // Each end of it is its user's.
        ("bash", ["-c", part, ..]) => *part == workshop::PART_SH,
        _ => false,
    }
}

/// How `create` and `secrets unset` ask which of some paths are there.
const IS_THERE: &str = "for f; do if [ -e \"$f\" ] || [ -L \"$f\" ]; then echo \"$f\"; fi; done";

/// How `create` asks for the names in some folders.
const NAMES: &str = "set -eu; for d; do if [ -d \"$d\" ]; then ls -A1 -- \"$d\"; fi; done";

/// Root does nothing in a folder that sessions write in: what is in it is its
/// user's to do. The steps of root that name such a folder at all are those of
/// [`root_may`], in a first run, in one that takes away what a factory had that
/// the chat shows no more, and in `secrets unset`, which takes a key's file away
/// by the container's own delete.
#[test]
fn root_does_nothing_below_a_folder_that_sessions_write_in() {
    let theirs: Vec<String> = MILLS
        .iter()
        .map(Mill::folder)
        .chain([FOLDERS_BEFORE.to_owned()])
        .flat_map(|folder| ["home", "tmp", "keys", "memory"].map(|name| format!("{folder}/{name}")))
        .collect();
    let named = |text: &str| theirs.iter().any(|at| text.contains(at.as_str()));
    let w = rows_world();
    let made = with_users(first(&w));
    run(&made, &w).unwrap();
    let unset = with_users(next(&made, &w));
    let alone = workshop::alone(&w.l, "secrets unset").unwrap();
    workshop::forget_copies(&unset, &alone, &[MILLS[0].key], &mut |_| {}).unwrap();
    drop(alone);
    let key = format!("{}/keys/{}", MILLS[0].folder(), MILLS[0].key);
    let goes =
        |c: &provision::Call| matches!(c, provision::Call::RemoveFile(_, at) if at.as_str() == key);
    assert!(unset.port().calls().iter().any(goes), "no key was unset");
    shown(&w, &["acme-web"]);
    let again = with_users(next(&made, &w));
    run(&again, &w).unwrap();
    for f in [made, unset, again] {
        let mut seen = 0;
        for call in f.port().calls() {
            let right = match &call {
                provision::Call::Exec(_, run, _) if !named(&run.cmd.args().join(" ")) => continue,
                provision::Call::Exec(_, run, _) => {
                    run.who != provision::Who::Root || root_may(run, &theirs)
                }
                call if !named(&format!("{call:?}")) => continue,
                provision::Call::Put(_, to, _) => matches!(to.owner, provision::Owner::User(_)),
                provision::Call::RemoveFile(_, at) => {
                    at.as_str().rsplit_once('/').is_some_and(|(folder, _)| {
                        folder.ends_with("/keys") && theirs.iter().any(|t| t == folder)
                    })
                }
                _ => false,
            };
            assert!(right, "{call:?}");
            seen += 1;
        }
        assert!(seen > 0, "no step was seen");
    }
}

/// An adapter host whose repository left the settings leaves its user behind,
/// as a factory does: it reaches nothing.
#[test]
fn a_repository_taken_out_leaves_a_user_that_reaches_nothing() {
    let w = rows_world();
    let f = with_users(first(&w));
    let all = "tehas-ad-0123abcd:x:2099:2099::/nonexistent:/usr/sbin/nologin\n\
               tehas-ad-of-somebody:x:2098:2098::/nonexistent:/usr/sbin/nologin\n";
    f.answer(&["getent passwd"], 0, all);
    f.answer(&["getent passwd tehas-ad-0123abcd"], 0, all);
    run(&f, &w).unwrap();
    assert_eq!(chain(&f, 2099), ["counter reject"]);
    assert!(
        !f.input_of("/etc/industry-fence.nft")
            .unwrap()
            .contains("2098")
    );
}

/// A session hears which of its repositories it has no way to, and a session
/// that reaches all of them hears nothing. It does not hear who else names it.
#[test]
fn a_sessions_unit_names_the_repositories_it_does_not_reach() {
    let w = rows_world();
    millwright_says(&w, "MW_BACKLOG=acme/backlog\n", "MW_BACKLOG=Acme/Backlog\n");
    let f = with_users(first(&w));
    pin_is(&f, BACKLOG, &pin('1'));
    run(&f, &w).unwrap();
    for (mill, spelled) in MILLS.iter().zip(["acme/backlog", "Acme/Backlog"]) {
        let unit = lines(&f, &mill.unit());
        let starts = unit.iter().find(|l| l.starts_with("ExecStart=")).unwrap();
        let ends = format!("--refused 192.0.2.1 --unreached {spelled}");
        assert!(starts.ends_with(&ends), "{starts}");
    }
    let f = made_anew(&rows_world());
    for mill in &MILLS {
        assert!(!lines(&f, &mill.unit()).join("\n").contains("unreached"));
    }
}

/// The adapter hosts are there before a session can ask one.
#[test]
fn the_hosts_start_before_the_sessions() {
    let w = rows_world();
    let f = with_users(first(&w));
    run(&f, &w).unwrap();
    let ran = f.ran();
    let listens = |m: &Mill| {
        position(
            &ran,
            &format!("systemctl restart industry-agent-{}.socket", m.id),
        )
    };
    let first = MILLS.iter().map(listens).min().unwrap();
    for repository in [WEB, API, SETTINGS] {
        let host = format!("systemctl enable --now industry-adapter@{}", id(repository));
        assert!(position(&ran, &host) < first, "{repository}");
    }
}

/// The adapter host does not start on a number that is no user's: the user is
/// made first. A user that is no longer wanted is never deleted, so its number
/// goes to nobody else.
#[test]
fn a_user_is_made_before_a_host_lets_it_in_and_is_never_deleted() {
    let w = rows_world();
    millwright_says(&w, "", "MW_BACKLOG=acme/backlog\n");
    let one = with_users(first(&w));
    pin_is(&one, BACKLOG, &pin('1'));
    run(&one, &w).unwrap();
    for mill in &MILLS {
        let made = |l: &String| l.contains("useradd ") && l.ends_with(&mill.user());
        let made = one.ran().iter().position(made);
        let made = made.unwrap_or_else(|| panic!("no user of {}", mill.factory));
        let unit = format!("industry-adapter@{}.service", id(mill.repository));
        assert!(made < position(&one.ran(), &format!("put workshop:{UNITS}/{unit} ")));
    }
    millwright_says(&w, "MW_BACKLOG=acme/backlog\n", "");
    let two = with_users(next(&one, &w));
    pin_is(&two, BACKLOG, &pin('1'));
    run(&two, &w).unwrap();
    assert_eq!(let_in(&two, BACKLOG), [MILLS[0].uid.to_string()]);
    // The host that runs still lets in the other's, until it starts again.
    let again = format!("systemctl restart industry-adapter@{}", id(BACKLOG));
    position(&two.ran(), &again);
    for f in [&one, &two] {
        assert!(!f.ran().iter().any(|l| deletes_ours(l)));
    }
}

/// Whether the step `line` deletes a user a session ran as. 2.1's own user of
/// another name still goes.
fn deletes_ours(line: &str) -> bool {
    let ours = [" mill-", " workshop-agent"];
    line.contains("userdel") && ours.iter().any(|u| line.contains(u))
}

/// Each factory's sessions ask for their queue on a socket of their own, which
/// their user alone may open and whose name tells the workshop the factory.
#[test]
fn each_factorys_queue_has_a_socket_for_its_own_user() {
    let w = rows_world();
    let f = made_anew(&w);
    let handed = lines(
        &f,
        &format!("{UNITS}/industry-workshop.service.d/mills.conf"),
    );
    let handed = words(&handed, "Sockets=");
    for mill in &MILLS {
        let name = format!("industry-workshop-mill-{}.socket", mill.id);
        let unit = lines(&f, &format!("{UNITS}/{name}"));
        for line in [
            format!("ListenStream=/run/industry/mill-{}.sock", mill.id),
            format!("FileDescriptorName=mill-{}", mill.id),
            format!("SocketGroup={}", mill.user()),
            "SocketUser=root".to_owned(),
            "SocketMode=0660".to_owned(),
        ] {
            assert!(unit.contains(&line), "{line}: {unit:#?}");
        }
        assert!(handed.contains(&name), "{handed:?}");
    }
    assert_eq!(handed.len(), MILLS.len(), "{handed:?}");
}

/// Over the network a session reaches the model's relay, the host's front and the
/// way to the factories' read ports, and not the people's address. The user of before reaches nothing.
#[test]
fn a_session_reaches_the_relay_the_front_and_the_read_ports_and_no_other() {
    let w = rows_world();
    let f = made_anew(&w);
    assert_eq!(chain(&f, 991), ["counter reject"]);
    for mill in &MILLS {
        assert_eq!(
            chain(&f, mill.uid),
            [
                "ip daddr 127.0.0.1 tcp dport 47810 accept",
                "ip daddr 192.0.2.1 tcp dport 80 accept",
                "ip daddr 192.0.2.1 tcp dport 8483 accept",
                "counter reject",
            ]
        );
    }
}

/// On a host of 2.2 the one socket of before is shut and its sessions are
/// ended before the fence is loaded and the workshop starts again. The keys
/// they read are taken away, and no step writes or takes away their memory.
#[test]
fn the_socket_of_before_is_shut_and_its_memory_left_as_it_was() {
    let w = rows_world();
    let f = with_users(next(&made_anew(&w), &w));
    applied_is(&f, "of 2.2");
    f.seed(ON, &format!("{UNITS}/industry-agent.socket"), "[Socket]\n");
    f.seed(
        ON,
        &format!("{FOLDERS_BEFORE}/memory/memory.db"),
        "of before",
    );
    run(&f, &w).unwrap();
    let ran = f.ran();
    let shut = position(&ran, "systemctl disable --now industry-agent.socket");
    let ended = step(&ran, &["systemctl stop", "industry-agent@*.service"]);
    assert!(shut < ended, "a session could start again");
    assert!(ended < position(&ran, LOAD) && ended < position(&ran, STARTS));
    step(&ran, &["rm ", &format!("{FOLDERS_BEFORE}/keys")]);
    let memory = format!("{FOLDERS_BEFORE}/memory/memory.db");
    let changes = ["rm ", "mv ", "chown ", "chmod ", "put "];
    let touched = |l: &&String| l.contains(&memory) && changes.iter().any(|c| l.contains(c));
    let touched: Vec<_> = ran.iter().filter(touched).collect();
    assert!(touched.is_empty(), "{touched:#?}");
}

/// Each factory's memory begins with its part of the one that every session
/// wrote before: the user of that one gives it and the factory's own takes it,
/// while no session runs. It is asked at every run that writes, so after a way
/// back to an earlier release too.
#[test]
fn a_factorys_memory_takes_its_part_while_no_session_runs() {
    let w = rows_world();
    let f = with_users(next(&made_anew(&w), &w));
    applied_is(&f, "of 2.2");
    f.seed(ON, &format!("{UNITS}/industry-agent.socket"), "[Socket]\n");
    run(&f, &w).unwrap();
    let ran = f.ran();
    let ended = step(&ran, &["systemctl stop", "industry-agent@*.service"]);
    for mill in &MILLS {
        let part = step(
            &ran,
            &[
                "memory-part give",
                &format!(
                    "{} {FOLDERS_BEFORE}/memory {FOLDERS_BEFORE}/tmp {} {}/memory",
                    mill.factory,
                    mill.user(),
                    mill.folder()
                ),
            ],
        );
        let listens = format!("systemctl restart industry-agent-{}.socket", mill.id);
        assert!(ended < part && part < position(&ran, &listens));
    }
}

/// A part whose giver or taker fails fails the step, so no session starts on
/// a memory that lacks its holds.
#[test]
fn a_part_that_fails_at_either_end_fails_the_step() {
    let dir = testing::TestDir::new("mill-part");
    let shim = dir.join("runuser");
    // Runs `-u USER -- PROGRAM memory-part WAY ...` as told by WAY's variable.
    let text = "#!/bin/sh\nif [ \"$6\" = give ]; then echo part; exit \"$GIVE\"; fi\n\
                cat >/dev/null; exit \"$TAKE\"\n";
    write_mode(&shim, text, 0o755);
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap()
    );
    for (give, take, good) in [("0", "0", true), ("1", "0", false), ("0", "1", false)] {
        let ran = std::process::Command::new("bash")
            .args(["-c", workshop::PART_SH, "part", "f", "/a", "/b", "u", "/c"])
            .env("PATH", &path)
            .env("GIVE", give)
            .env("TAKE", take)
            .status()
            .unwrap();
        assert_eq!(ran.success(), good, "give {give}, take {take}");
    }
}

/// Whoever may open a session's socket is a session: the workshop's user
/// alone may, and each connection is a session of its own. Its file goes with it.
#[test]
fn a_sessions_socket_is_the_workshops_alone() {
    let w = rows_world();
    let f = made_anew(&w);
    for mill in &MILLS {
        let unit = lines(&f, &format!("{UNITS}/industry-agent-{}.socket", mill.id));
        for line in [
            &*format!("ListenStream=/run/industry-agent-{}.sock", mill.id),
            "SocketUser=millwright",
            "SocketGroup=millwright",
            "SocketMode=0600",
            "Accept=yes",
            "RemoveOnStop=yes",
        ] {
            assert!(unit.iter().any(|l| l == line), "{line}: {unit:#?}");
        }
    }
}

/// Each unit has every fence that the agent's one unit had.
#[test]
fn each_sessions_unit_has_every_line_of_the_agents_unit() {
    let w = rows_world();
    let f = made_anew(&w);
    for mill in &MILLS {
        let unit = lines(&f, &mill.unit());
        for line in [
            "StandardInput=socket",
            "StandardOutput=socket",
            "KillMode=control-group",
            "ProtectHome=tmpfs",
            "RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK",
            "PrivateDevices=yes",
            "RestrictSUIDSGID=yes",
            "LimitCORE=0",
            &format!("TemporaryFileSystem={}/settings:ro", mill.folder()),
        ] {
            assert!(unit.iter().any(|l| l == line), "{line}: {unit:#?}");
        }
        let hidden = words(&unit, "InaccessiblePaths=");
        for path in [
            "-/var/lib/industry-workshop",
            "-/var/lib/industry-workshop-keys",
            "-/var/lib/industry-workshop-relay",
            "-/run/systemd/resolve",
            "-/run/dbus",
        ] {
            assert!(hidden.iter().any(|h| h == path), "{path}: {hidden:?}");
        }
    }
}

/// A session reads the rows and the names of its own factory: files of its
/// own stand over the container's, the folder they lie in is root's, and the
/// units and the socket on which systemd tells of them are hidden.
#[test]
fn a_session_is_shown_the_rows_and_names_of_its_own_factory_alone() {
    let w = rows_world();
    for mill in &MILLS {
        let env = w
            .repo
            .join(format!("factories/{}/instance.env", mill.factory));
        let text = std::fs::read_to_string(&env).unwrap();
        std::fs::write(&env, format!("{text}TEHAS_DOMAIN={}.lan\n", mill.factory)).unwrap();
    }
    let f = made_anew(&w);
    let folder = "/etc/industry-mills";
    position(
        &f.ran(),
        &format!("install -d -m 0700 -o root -g root {folder}"),
    );
    for (mill, other) in [(&MILLS[0], &MILLS[1]), (&MILLS[1], &MILLS[0])] {
        let unit = lines(&f, &mill.unit());
        let over = words(&unit, "BindReadOnlyPaths=");
        // A container without rows has neither rows file, so that one may miss.
        for (may, name, at) in [
            ("-", "rows.json", "/etc/industry/adapter/rows.json"),
            ("", "hosts", "/etc/hosts"),
        ] {
            let own = format!("{folder}/{}/{name}", mill.id);
            assert!(over.contains(&format!("{may}{own}:{at}")), "{over:?}");
            let text = lines(&f, &own).join("\n");
            assert!(!text.contains(other.factory), "{own}: {text}");
            assert!(!text.contains(&id(other.repository)), "{own}: {text}");
        }
        let rows = lines(&f, &format!("{folder}/{}/rows.json", mill.id)).join("\n");
        assert!(rows.contains(&id(mill.repository)), "{rows}");
        let hosts = lines(&f, &format!("{folder}/{}/hosts", mill.id));
        let own = format!("192.0.2.1 {}.lan", mill.factory);
        assert!(hosts.contains(&own), "{hosts:?}");
        let hidden = words(&unit, "InaccessiblePaths=");
        for path in [UNITS, "/run/systemd/io.systemd.Manager"] {
            assert!(hidden.contains(&format!("-{path}")), "{path}: {hidden:?}");
        }
    }
}

/// The records of all factories are open to every user of the container. A
/// session has the folder of its own factory's alone, read only, and the
/// workshop, whose watch and console read them all, has them all.
#[test]
fn a_session_is_shown_the_record_of_its_own_factory_alone() {
    use provision::Machines as _;
    let w = rows_world();
    let f = made_anew(&w);
    let on = Target::Service(Service::Workshop);
    let (from, at) = f.port().shown(&on).unwrap().expect("the records are shown");
    for (mill, other) in [(&MILLS[0], &MILLS[1]), (&MILLS[1], &MILLS[0])] {
        // The host has a folder for each, and the container the same.
        assert!(from.as_path().join(mill.factory).is_dir());
        let unit = lines(&f, &mill.unit());
        let empty = words(&unit, "TemporaryFileSystem=");
        assert!(
            empty.contains(&"/var/lib/industry-read:ro".to_owned()),
            "{empty:?}"
        );
        assert!(at.as_str().starts_with("/var/lib/industry-read/"));
        let mut over = words(&unit, "BindReadOnlyPaths=");
        over.retain(|path| path.contains("industry-read"));
        assert_eq!(over, [format!("-{}/{}", at.as_str(), mill.factory)]);
        assert!(!unit.iter().any(|line| line.contains(other.factory)));
    }
    let whole = lines(&f, &format!("{UNITS}/industry-workshop.service"));
    let of_records = |line: &&String| line.contains("/var/lib/industry-read");
    let named: Vec<_> = whole.iter().filter(of_records).collect();
    assert_eq!(named.len(), 1, "{named:?}");
    let told: Vec<_> = words(&whole, "ExecStart=");
    let after = |flag: &str| told[told.iter().position(|w| w == flag).unwrap() + 1].clone();
    assert_eq!(after("--read-records"), at.as_str());
    let keys = service_containers::read_keys_folder();
    assert_eq!(after("--read-keys"), keys);
    let adapter = adapter(&f, MILLS[0].repository);
    let hidden = words(&adapter, "InaccessiblePaths=");
    assert!(hidden.contains(&"-/var/lib/industry-read".to_owned()));
}

/// A host of before has no record of how a factory is read, and one that is
/// missing stops its reads. So each has its first, and the container is shown
/// them, before the workshop that goes by them starts.
#[test]
fn the_records_are_there_before_the_workshop_starts() {
    let w = rows_world();
    let records = w.l.read_records();
    assert!(!records.exists());
    let f = with_users(first(&w));
    f.fail(STARTS);
    assert!(run(&f, &w).is_err());
    for mill in &MILLS {
        let record = factory_read::Record::read(&records, mill.factory, chrono::Utc::now());
        assert_eq!(*record.unwrap().road(), factory_read::Road::Mcp);
    }
    let ran = f.ran();
    assert!(position(&ran, "show workshop ") < position(&ran, STARTS));
}

/// Nothing that is written for a factory's sessions tells of another.
#[test]
fn no_file_of_a_factorys_folder_names_another() {
    let w = rows_world();
    let f = made_anew(&w);
    for (mill, other) in [(&MILLS[0], &MILLS[1]), (&MILLS[1], &MILLS[0])] {
        let bodies = f.port().bodies().into_iter();
        let own: Vec<(String, String)> = bodies
            .map(|(_, at, b)| (at.as_str().to_owned(), String::from_utf8(b).unwrap()))
            .filter(|(at, _)| at.starts_with(&mill.folder()))
            .collect();
        assert!(!own.is_empty(), "nothing was written for {}", mill.factory);
        for (at, text) in &own {
            // The made-up key has a factory's name in it.
            let text = text.replace(MCP_KEY, "");
            for foreign in [other.id, other.factory, other.repository, other.key] {
                assert!(!at.contains(foreign), "{at}");
                assert!(!text.contains(foreign), "{at}: {foreign}: {text}");
            }
        }
    }
}

/// A factory that the chat shows no more: its sessions end before the fence
/// is loaded, and its user reaches nothing and is let in nowhere. The user
/// stays, and has all of it again when the factory comes back.
#[test]
fn a_factory_taken_out_leaves_a_user_that_reaches_nothing() {
    let w = rows_world();
    millwright_says(&w, "MW_BACKLOG=acme/backlog\n", "MW_BACKLOG=acme/backlog\n");
    let answers = |f: Fake| {
        pin_is(&f, BACKLOG, &pin('1'));
        with_users(f)
    };
    let [web, api] = &MILLS;
    let one = answers(first(&w));
    run(&one, &w).unwrap();
    shown(&w, &["acme-web"]);
    let two = answers(next(&one, &w));
    run(&two, &w).unwrap();
    let ran = two.ran();
    let sessions = format!("industry-agent-{}@*.service", api.id);
    let ended = step(&ran, &["systemctl stop", &sessions]);
    let socket = format!("industry-agent-{}.socket", api.id);
    assert!(step(&ran, &["disable --now", &socket]) < ended);
    assert!(ended < position(&ran, LOAD), "{ran:#?}");
    assert_eq!(chain(&two, api.uid), ["counter reject"]);
    assert_eq!(let_in(&two, BACKLOG), [web.uid.to_string()]);
    // No host lets the user in any more when its key goes.
    let host = format!("industry-adapter@{}.service", id(API));
    let down = step(&ran, &["disable --now", &host]);
    assert!(down < step(&ran, &["rm ", &format!("{}/keys", api.folder())]));
    // Nor is its queue's socket there once the workshop is not handed it.
    let queue = format!("industry-workshop-mill-{}.socket", api.id);
    assert!(position(&ran, STARTS) < step(&ran, &["queue-out", &queue]));
    assert!(!ran.iter().any(|l| deletes_ours(l)), "{ran:#?}");

    shown(&w, &["acme-web", "acme-api"]);
    let three = answers(after(&two, &w));
    run(&three, &w).unwrap();
    assert_eq!(chain(&three, api.uid), chain(&three, web.uid));
    assert_eq!(let_in(&three, API), [api.uid.to_string()]);
}

/// A factory with a new name is another factory to its sessions: it has a
/// user of its own, and the user of the old name reaches nothing.
#[test]
fn a_factory_renamed_has_a_new_user_and_the_old_one_reaches_nothing() {
    let w = rows_world();
    let one = made_anew(&w);
    also(&w, "acme-app");
    let env = w.repo.join("factories/acme-app/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(&env, text.replace("example-org/acme-app", API)).unwrap();
    std::fs::remove_dir_all(w.repo.join("factories/acme-api")).unwrap();
    shown(&w, &["acme-web", "acme-app"]);
    let new = Mill {
        factory: "acme-app",
        id: "33db93d0",
        uid: 3003,
        repository: API,
        key: "INDUSTRY_MCP_KEY_ACME_APP",
    };
    let two = with_users(next(&one, &w));
    new.there(&two);
    run(&two, &w).unwrap();
    assert_eq!(chain(&two, MILLS[1].uid), ["counter reject"]);
    assert_eq!(chain(&two, new.uid), chain(&two, MILLS[0].uid));
    assert_eq!(let_in(&two, API), [new.uid.to_string()]);
}

/// The two names have one id. Each user, folder and socket goes by it.
#[test]
fn two_factories_with_one_id_are_refused_before_any_step() {
    let w = rows_world();
    let both = ["acme-hyke", "acme-ijda"];
    both.iter().for_each(|name| also(&w, name));
    shown(&w, &["acme-web", "acme-hyke", "acme-ijda"]);
    let f = with_users(first(&w));
    let Err(Stop::Settings(why)) = run(&f, &w) else {
        panic!("one id for two factories was taken");
    };
    assert!(both.iter().all(|name| why.contains(name)), "{why}");
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

/// A person who runs it hears of a repository that two factories name while
/// nothing is changed yet, and of none where no two do.
#[test]
fn a_repository_of_two_factories_is_said_before_the_first_step() {
    let w = rows_world();
    let said_at = |w: &World| {
        let f = with_users(first(w));
        pin_is(&f, BACKLOG, &pin('1'));
        let s = match provision::layout::load_settings(&w.l, &w.repo) {
            Ok(s) => s,
            Err(p) => panic!("{p}"),
        };
        let mut said = Vec::new();
        create(&f, w, &s, &mut |l: &str| {
            said.push((f.ran().len(), l.to_lowercase()));
        })
        .unwrap();
        said.retain(|(_, l)| MILLS.iter().all(|m| l.contains(m.factory)));
        said
    };
    assert_eq!(said_at(&w), []);
    millwright_says(
        &w,
        "MW_BACKLOG=acme/backlog\n",
        "MW_BACKLOG=Acme/Backlog\nMW_COMPONENTS=web=example-org/acme-web\n",
    );
    let said = said_at(&w);
    for repository in [BACKLOG, WEB] {
        let first = said.iter().find(|(_, l)| l.contains(repository));
        assert_eq!(
            first.map(|(ran, _)| *ran),
            Some(0),
            "{repository}: {said:#?}"
        );
    }
}

/// The repository that the chat's own reports go to is no factory's: its host
/// serves the workshop, and no session.
#[test]
fn the_repository_of_the_chats_reports_lets_in_no_session() {
    let w = rows_world();
    with_obeya(&w);
    secret(
        &w,
        "INDUSTRY_ANNEX_OBEYA_KEY",
        "obeya-key-0123456789abcdefghijklmnopqrst",
    );
    let reports = "tehas-app/tehas-annex-obeya";
    let f = with_users(first(&w));
    pin_is(&f, reports, &pin('1'));
    let user = format!("tehas-ad-{}", id(reports));
    f.answer(
        &[&format!("getent passwd {user}")],
        0,
        &format!("{user}:x:2006:2006::/nonexistent:/usr/sbin/nologin\n"),
    );
    run(&f, &w).unwrap();
    let unit = adapter(&f, reports);
    assert!(unit.contains(&"Environment=TEHAS_ADAPTER_LOGIN_UID=990".to_owned()));
    for none in ["AGENT_UID", "/agent", "TEHAS_ADAPTER_FOR"] {
        assert!(!unit.iter().any(|l| l.contains(none)), "{none}: {unit:#?}");
    }
}

/// A run that ends on the way leaves the rest to the next one, which loads
/// the fence and starts each factory's sockets with what it wrote.
#[test]
fn a_run_cut_on_the_way_is_finished_by_the_next() {
    for part in [LOAD, STARTS] {
        let w = rows_world();
        let cut = with_users(first(&w));
        cut.fail(part);
        assert!(run(&cut, &w).is_err(), "{part}");
        let f = with_users(next(&cut, &w));
        run(&f, &w).unwrap();
        let ran = f.ran();
        for mill in &MILLS {
            let starts = |l: &String| {
                let word = ["systemctl restart", "systemctl enable --now"];
                word.iter().any(|w| l.contains(w))
                    && l.contains(&format!("industry-agent-{}.socket", mill.id))
            };
            let starts = ran.iter().position(starts);
            let starts = starts.unwrap_or_else(|| panic!("{part}: {}", mill.factory));
            assert!(position(&ran, LOAD) < starts, "{part}: {ran:#?}");
        }
        position(&ran, STARTS);
    }
}

/// The question whether 2.1's records need no carry.
const CARRIED: &str = "for p; do if test -e";

/// `f`, whose container has the folder of the keys of 2.2, or has not, and
/// answers `carried` to whether the records of 2.1 need no carry. Its chat had
/// both factories.
fn of_before(f: Fake, keys: bool, carried: i32) -> Fake {
    let folder = format!("{FOLDERS_BEFORE}/keys");
    let there = if keys {
        format!("{folder}\n")
    } else {
        String::new()
    };
    f.answer(&["for f; do if [ -e", &folder], 0, &there);
    f.answer(&[CARRIED], carried, "");
    held(&f, &[MILLS[0].key, MILLS[1].key]);
    f
}

/// The question for the names in the folders of the keys and of the factories'
/// settings.
const HELD: &str = "for d; do if [ -d";

/// The folders it asks for, all that tell of the chat of before: of the
/// workshop's copies of the keys, of those of 2.2's sessions, and of the
/// factories' settings.
fn held_in() -> String {
    format!(
        " names {} {FOLDERS_BEFORE}/keys {}",
        workshop::SECRETS,
        workshop::CONFIG_2_1
    )
}

/// The container answers `names` where all of those are asked for.
fn held(f: &Fake, names: &[&str]) {
    f.answer(&[HELD, &held_in()], 0, &(names.join("\n") + "\n"));
}

/// The record of the keys to be renewed: each factory with the sum of its key.
fn record(w: &World) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(w.l.root.join("var/lib/industry-chat-keys"));
    let text = text.unwrap_or_default();
    let two = |l: &str| l.split_once(' ').map(|(f, s)| (f.to_owned(), s.to_owned()));
    text.lines().map(|l| two(l).unwrap()).collect()
}

/// The factories of [`record`].
fn recorded(w: &World) -> Vec<String> {
    record(w).into_iter().map(|(factory, _)| factory).collect()
}

/// On a host of 2.2, or of 2.1 with its records still to be carried, the first
/// run keeps, in a file of root's own, which keys are to be renewed: a sum of
/// each, never the key. A new host has none, and a second run keeps nothing
/// more. Where the container does not say what it was, the run stops before
/// it takes anything away.
#[test]
fn the_first_run_keeps_which_keys_are_to_be_renewed() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = rows_world();
    let kept = w.l.root.join("var/lib/industry-chat-keys");
    let new = of_before(with_users(first(&w)), false, 0);
    run(&new, &w).unwrap();
    assert!(!kept.exists(), "a new host has no such key");
    for (of, keys, carried) in [("of 2.2", true, 0), ("of 2.1", false, 1)] {
        let f = of_before(with_users(next(&new, &w)), keys, carried);
        applied_is(&f, of);
        run(&f, &w).unwrap();
        let text = std::fs::read_to_string(&kept).unwrap();
        let names: Vec<&str> = text.lines().filter_map(|l| l.split(' ').next()).collect();
        assert_eq!(names, MILLS.each_ref().map(|m| m.factory), "{of}");
        assert!(!text.contains(MCP_KEY), "a key is kept");
        let mode = std::fs::metadata(&kept).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        std::fs::write(&kept, "as it was\n").unwrap();
        let f = of_before(with_users(next(&new, &w)), false, 0);
        run(&f, &w).unwrap();
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "as it was\n");
        std::fs::remove_file(&kept).unwrap();
    }

    let (folder, all) = (format!("{FOLDERS_BEFORE}/keys"), held_in());
    for (question, there) in [
        (vec!["for f; do if [ -e", folder.as_str()], false),
        (vec![CARRIED], false),
        (vec![HELD, &all], true),
    ] {
        let f = of_before(with_users(next(&new, &w)), there, 0);
        applied_is(&f, "of before");
        f.answer(&question, 124, "");
        let Err(Stop::Failed(why)) = run(&f, &w) else {
            panic!("{question:?}: the run did not stop");
        };
        assert!(why.contains("had one user before"), "{why}");
        assert!(
            why.ends_with("run sudo industry workshop create again"),
            "{why}"
        );
        assert!(!kept.exists());
        let takes = |l: &String| l.contains("rm -rf") && l.contains(FOLDERS_BEFORE);
        assert!(!f.ran().iter().any(takes), "{:#?}", f.ran());
    }
}

/// Which keys are to be renewed goes by the factories that the chat of before
/// had, and not by those that the settings name at the first run: one that is
/// alone by then has its key renewed, one that was alone before has not, nor
/// has one that came to the chat since. A factory whose key an unset took is
/// told by its settings file.
#[test]
fn which_keys_are_to_be_renewed_goes_by_the_chat_of_before() {
    let [web, api] = [MILLS[0].key, MILLS[1].key];
    let both = ["acme-web", "acme-api"];
    for (before, now, kept) in [
        (&[web, api][..], &both[..1], &both[..]),
        (
            &[web, "acme-web.env", "acme-api.env"],
            &both[..1],
            &both[..],
        ),
        (&[web, "acme-web.env", ".cut"], &both[..], &[]),
        (&[web, "acme-old.env"], &both[..], &both[..1]),
    ] {
        for (keys, carried) in [(true, 0), (false, 1)] {
            let w = rows_world();
            shown(&w, now);
            let new = of_before(with_users(first(&w)), false, 0);
            run(&new, &w).unwrap();
            let f = of_before(with_users(next(&new, &w)), keys, carried);
            applied_is(&f, "of before");
            held(&f, before);
            run(&f, &w).unwrap();
            assert_eq!(recorded(&w), kept, "{before:?}, {now:?}");
        }
    }
}

/// A factory that is taken out of the chat between a run that was cut and the
/// next one stays in the record.
#[test]
fn a_factory_taken_out_after_a_cut_run_stays_in_the_record() {
    let w = rows_world();
    let new = of_before(with_users(first(&w)), false, 0);
    run(&new, &w).unwrap();
    let f = of_before(with_users(next(&new, &w)), true, 0);
    applied_is(&f, "of 2.2");
    f.fail("part acme-web ");
    run(&f, &w).unwrap_err();
    let whole = record(&w);
    assert_eq!(recorded(&w), MILLS.each_ref().map(|m| m.factory));
    shown(&w, &["acme-web"]);
    let f = of_before(with_users(next(&new, &w)), true, 0);
    applied_is(&f, "of 2.2");
    run(&f, &w).unwrap();
    assert_eq!(record(&w), whole);
}

/// A factory that was out of the chat at the first run and is in it again
/// later is named by the doctor when it has the key it had, and not while it is
/// out.
#[test]
fn a_factory_that_comes_back_to_the_chat_with_its_key_is_named() {
    let w = rows_world();
    let new = of_before(with_users(first(&w)), false, 0);
    run(&new, &w).unwrap();
    let secrets = std::fs::read_to_string(w.secrets.join("industry.env")).unwrap();
    let named = |f: &Fake| {
        let s = settings::load(&w.repo).unwrap();
        let left =
            service_containers::chat_keys_left(f, &w.l, &s, Ok((&secrets, &secrets)), &mut |_| {});
        let of = |l: &String| l.contains("sudo industry secrets renew acme-api");
        left.iter().any(of)
    };
    shown(&w, &["acme-web"]);
    let f = of_before(with_users(next(&new, &w)), true, 0);
    applied_is(&f, "of 2.2");
    run(&f, &w).unwrap();
    assert!(!named(&f), "it is out of the chat");
    shown(&w, &["acme-web", "acme-api"]);
    let f = of_before(with_users(next(&new, &w)), false, 0);
    run(&f, &w).unwrap();
    assert!(named(&f), "{:?}", record(&w));
}

/// A line of an earlier run stays where nothing tells of its factory now: the
/// container had no key of it, or the host has none. One whose key the container
/// had gets the sum of the key of now.
#[test]
fn a_line_of_before_gives_way_to_the_key_of_now_alone() {
    let w = rows_world();
    let new = of_before(with_users(first(&w)), false, 0);
    run(&new, &w).unwrap();
    let kept = w.l.root.join("var/lib/industry-chat-keys");
    let was = "acme-web of-before\nacme-gone of-gone\nacme-old of-old\n";
    std::fs::write(&kept, was).unwrap();
    let f = of_before(with_users(next(&new, &w)), true, 0);
    applied_is(&f, "of 2.2");
    held(&f, &[MILLS[0].key, "acme-old.env"]);
    run(&f, &w).unwrap();
    let now = record(&w);
    assert_eq!(recorded(&w), ["acme-web", "acme-old", "acme-gone"]);
    assert_eq!(now[0].1.len(), 64, "the sum of now");
    assert_eq!(
        (now[1].1.as_str(), now[2].1.as_str()),
        ("of-old", "of-gone")
    );
}

/// On a host of 2.1 the workshop is stopped for its sessions' records before
/// the factories get their parts. A part that fails after that leaves it stopped,
/// and the run says so and what starts it.
#[test]
fn a_run_that_leaves_the_workshop_stopped_says_so() {
    let w = rows_world();
    let new = of_before(with_users(first(&w)), false, 0);
    run(&new, &w).unwrap();
    let is_active = ["systemctl is-active --quiet industry-workshop.service"];
    for (runs, says) in [(3, true), (0, false)] {
        let f = of_before(with_users(next(&new, &w)), false, 1);
        applied_is(&f, "of 2.1");
        f.answer(&is_active, runs, "");
        f.fail("part acme-web ");
        let Err(Stop::Failed(why)) = run(&f, &w) else {
            panic!("the run went on");
        };
        let ran = f.ran();
        let stop = position(&ran, "systemctl stop industry-workshop.service");
        assert!(stop < position(&ran, "part acme-web "), "{ran:#?}");
        let stopped =
            "\nthe workshop is stopped until a run of industry workshop create goes through";
        assert_eq!(why.contains(stopped), says, "{why}");
        assert!(why.contains("sudo industry workshop create"), "{why}");
    }
}

/// A run that finds the workshop's files applied stops nothing. Where it ends
/// early with the workshop stopped it does not say that it left it so.
///
/// Where the program has the people's address, their requests would wait at the
/// socket for a stopped workshop. So the run says that it starts it again, which
/// makes it one that writes, and where that one ends early the workshop is
/// stopped until the next, which it says.
#[test]
fn a_run_that_writes_nothing_says_nothing_of_a_stopped_workshop() {
    let w = rows_world();
    let new = of_before(with_users(first(&w)), false, 0);
    run(&new, &w).unwrap();
    let f = of_before(with_users(next(&new, &w)), false, 0);
    let is_active = ["systemctl is-active --quiet industry-workshop.service"];
    f.answer(&is_active, 3, "");
    // The one step that is left to it, on the host.
    let gate = w.l.gate_home().join(".ssh/authorized_keys");
    std::fs::remove_file(&gate).unwrap();
    f.fail(&gate.display().to_string());
    let mut said = Vec::new();
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap_or_else(|p| panic!("{p}"));
    let done = create(&f, &w, &s, &mut |l: &str| said.push(l.to_owned()));
    let Err(Stop::Failed(why)) = done else {
        panic!("the run went on: {said:#?}");
    };
    let says = |what: &str| said.iter().any(|l| l.contains(what));
    assert!(!says("already applied"), "{said:#?}");
    let again = "the workshop does not run: it is started again";
    assert!(says(again), "{said:#?}");
    assert!(why.contains("the workshop is stopped"), "{why}");
}

const APPLIED_LINE: &str = "workshop's files, programs and skills: already applied";

/// `mill`'s socket answers `exit` to whether it listens.
fn listening(f: &Fake, mill: &Mill, exit: i32) {
    let ask = format!(
        "systemctl is-active --quiet industry-agent-{}.socket",
        mill.id
    );
    f.answer(&[&ask], exit, "");
}

/// The container answers what it is asked of a copy of a key from its files, and
/// each factory has the key that `secrets` has for it, from an install that ended.
fn keys_answer(f: &Fake, secrets: &str) {
    use provision::{Ended, Install, MachineName, Ran, install_write};
    for mill in &MILLS {
        let on = Target::Factory(MachineName::new(mill.factory).unwrap());
        f.port().machine(&on, Presence::Running);
        install_write(f, mill.factory, &Install::Done("v3.0.0".to_owned())).unwrap();
    }
    let secrets = secrets.to_owned();
    f.port().guest(move |on, run, _, files| {
        let args = run.cmd.args();
        if !args.get(1)?.contains("printf 'mcp/%s'") {
            return None;
        }
        let key = match on {
            Target::Factory(name) => {
                settings::envfile::value_of(&secrets, &settings::mcp_key_env(name.as_str()))
            }
            Target::Service(_) => {
                let copy = files
                    .iter()
                    .find(|(at, _)| Some(at.as_str()) == args.last().map(|a| &**a));
                copy.map(|(_, text)| String::from_utf8(text.clone()).unwrap())
            }
        };
        let sum = |key: String| {
            settings::view::annex::sha256sum_of(format!("mcp/{}", key.trim_end()).as_bytes())
        };
        Some(Ran {
            ended: Ended::Exit(if key.is_some() { 0 } else { 3 }),
            stdout: key
                .map(|key| {
                    format!(
                        "{}  -
",
                        sum(key)
                    )
                })
                .unwrap_or_default()
                .into_bytes(),
            said: String::new(),
        })
    });
}

/// After a whole run a copy of a key that is changed or gone, the workshop's or
/// the sessions', is named by the doctor with the command that writes it: that
/// run applies all again, and the doctor is silent after it. A run that finds
/// each copy right writes and starts nothing, nor does one that a copy does not
/// tell.
#[test]
fn a_copy_of_a_key_that_is_changed_or_gone_is_written_again() {
    let mill = &MILLS[0];
    let copies = [
        format!("{}/{}", workshop::SECRETS, mill.key),
        format!("{}/keys/{}", mill.folder(), mill.key),
    ];
    let w = rows_world();
    let before = with_users(first(&w));
    run(&before, &w).unwrap();
    written_on_the_host(&before, &w);
    let secrets = std::fs::read_to_string(w.secrets.join("industry.env")).unwrap();
    let s = settings::load(&w.repo).unwrap();
    let doctor = |f: &Fake| {
        let mut said = Vec::new();
        let mut say = |line: &str| said.push(line.to_owned());
        let texts = Ok((&*secrets, &*secrets));
        let left = service_containers::chat_keys_left(f, &w.l, &s, texts, &mut say);
        assert_eq!(said, [""; 0]);
        left
    };
    let line = "the chat of acme-web does not have its factory's MCP key: all is applied again";
    for copy in &copies {
        for gone in [false, true] {
            let what = format!("{copy}, gone: {gone}");
            let f = match gone {
                true => super::rows::after_without(&before, &w, copy),
                false => after(&before, &w),
            };
            let f = with_users(f);
            if !gone {
                f.seed(
                    ON,
                    copy,
                    "another-0123456789abcdefghijklmnopqrs
",
                );
            }
            keys_answer(&f, &secrets);
            let left = doctor(&f);
            assert_eq!(left.len(), 1, "{what}: {left:#?}");
            assert!(
                left[0].ends_with(": sudo industry workshop create"),
                "{left:#?}"
            );
            let said = run(&f, &w).unwrap();
            assert!(said.iter().any(|l| l == line), "{what}: {said:#?}");
            assert!(!said.iter().any(|l| l == APPLIED_LINE), "{what}: {said:#?}");
            assert_eq!(doctor(&f), [""; 0], "{what}: after the command it names");
        }
    }

    let f = with_users(after(&before, &w));
    keys_answer(&f, &secrets);
    let whole = |f: &Fake, what: &str| {
        let had = steps_of(f);
        let said = run(f, &w).unwrap();
        assert!(said.iter().any(|l| l == APPLIED_LINE), "{what}: {said:#?}");
        assert!(!said.iter().any(|l| l == line), "{what}: {said:#?}");
        assert_eq!(steps_of(f), had, "{what}");
    };
    whole(&f, "each copy is right");
    for (status, out) in [
        (4, ""),
        (124, ""),
        (0, ""),
        (
            0, "no sum
",
        ),
    ] {
        let f = with_users(after(&before, &w));
        f.answer(&["printf 'mcp/%s'"], status, out);
        whole(&f, "a copy does not tell");
    }
}

/// The steps of a run, but the question whether the program's user is apart.
fn steps_of(f: &Fake) -> Vec<String> {
    let mut ran = f.ran();
    ran.retain(|l| !l.contains(" apart "));
    ran
}

/// A factory's socket that does not listen is started by a run that finds the
/// files applied, and the run names the factory. Nothing else is written,
/// stopped or started: the workshop and the other factory's sessions go on.
#[test]
fn a_socket_that_does_not_listen_is_started_alone() {
    for mill in &MILLS {
        let w = rows_world();
        let before = with_users(first(&w));
        run(&before, &w).unwrap();
        let f = with_users(next(&before, &w));
        listening(&f, mill, 3);
        let said = run(&f, &w).unwrap();
        let line = format!(
            "the chat of {} does not listen for its sessions: its socket is started",
            mill.factory
        );
        let of_chats: Vec<&String> = said
            .iter()
            .filter(|l| l.contains("does not listen"))
            .collect();
        assert_eq!(of_chats, [&line], "{said:#?}");
        assert!(said.iter().any(|l| l == APPLIED_LINE), "{said:#?}");
        let starts = ["enable", "restart"].map(|verb| {
            format!(
                "exec workshop: systemctl {verb} industry-agent-{}.socket",
                mill.id
            )
        });
        assert_eq!(steps_of(&f), starts, "{said:#?}");
    }
}

/// A socket whose unit is not there cannot be started: everything is applied
/// again, which writes the unit.
#[test]
fn a_socket_whose_unit_is_gone_is_written_again() {
    let w = rows_world();
    let before = with_users(first(&w));
    run(&before, &w).unwrap();
    written_on_the_host(&before, &w);
    let unit = format!("{UNITS}/industry-agent-{}.socket", MILLS[1].id);
    let f = with_users(super::rows::after_without(&before, &w, &unit));
    listening(&f, &MILLS[1], 4);
    let said = run(&f, &w).unwrap();
    let line = "the chat of acme-api does not listen for its sessions: a unit is not there, so \
                all is applied again";
    assert!(said.iter().any(|l| l == line), "{said:#?}");
    assert!(!said.iter().any(|l| l == APPLIED_LINE), "{said:#?}");
    lines(&f, &unit);
    let ran = f.ran();
    let listens = format!("systemctl restart industry-agent-{}.socket", MILLS[1].id);
    let at = |what: &str| ran.iter().filter(|l| l.contains(what)).count();
    assert_eq!((at(&listens), at(STARTS)), (1, 1), "{ran:#?}");
}

/// A factory that the chat does not show has no socket, and that makes no run
/// apply again: one that is out of the chat's list, and one that is out of the
/// settings.
#[test]
fn a_factory_without_a_chat_makes_no_run_apply_again() {
    for leaves_the_settings in [false, true] {
        let w = rows_world();
        let mut before = with_users(first(&w));
        run(&before, &w).unwrap();
        written_on_the_host(&before, &w);
        shown(&w, &["acme-web"]);
        if leaves_the_settings {
            std::fs::remove_dir_all(w.repo.join("factories/acme-api")).unwrap();
        }
        for applies in [true, false, false] {
            let f = with_users(after(&before, &w));
            listening(&f, &MILLS[1], 3);
            f.answer(&["is-active --quiet industry-agent.socket"], 4, "");
            let said = run(&f, &w).unwrap();
            let of_chats = said.iter().filter(|l| l.contains("does not listen"));
            assert_eq!(of_chats.count(), 0, "{said:#?}");
            assert_eq!(
                said.iter().any(|l| l == APPLIED_LINE),
                !applies,
                "{said:#?}"
            );
            if applies {
                before = f;
            } else {
                assert_eq!(steps_of(&f), [""; 0], "{said:#?}");
            }
        }
    }
}

/// Where systemd does not say whether a socket listens, the run stops with the
/// factory's name before any step, and does not say that all is applied.
#[test]
fn a_socket_that_is_not_known_to_listen_stops_the_run() {
    let w = rows_world();
    let before = with_users(first(&w));
    run(&before, &w).unwrap();
    let f = with_users(next(&before, &w));
    listening(&f, &MILLS[1], 1);
    let Err(Stop::Failed(why)) = run(&f, &w) else {
        panic!("the run went on: {:#?}", f.ran());
    };
    let begins = "whether the chat of acme-api listens for its sessions is not known: ";
    assert!(why.starts_with(begins), "{why}");
    assert_eq!(steps_of(&f), [""; 0]);
}

/// Which keys are to be renewed is kept before the first of the steps: wherever
/// such a run stops in them, the next one and the doctor have it.
#[test]
fn which_keys_are_to_be_renewed_is_kept_before_any_step() {
    let w = rows_world();
    let kept = w.l.root.join("var/lib/industry-chat-keys");
    let new = of_before(with_users(first(&w)), false, 0);
    run(&new, &w).unwrap();
    let answers = provision::layout::Answers {
        settings_url: "https://git.example.org/acme/settings".to_owned(),
        settings_dir: None,
        names: Some("example".to_owned()),
    };
    provision::layout::save(&w.l, &answers).unwrap();
    // The first of the steps is the second that forgets what was applied: the
    // stop of a workshop without its sockets has the other, before all else.
    let forgets = "rm -f -- /var/lib/industry-workshop.applied";
    for stop in [forgets, "part acme-web "] {
        assert!(!kept.exists());
        let f = of_before(with_users(next(&new, &w)), true, 0);
        applied_is(&f, "of 2.2");
        f.answer(&["test -e", "interface.conf"], 1, "");
        if stop == forgets {
            let seen = std::sync::atomic::AtomicUsize::new(0);
            f.port().guest(move |t, run, _, _| {
                let ours = crate::common::fake::exec_text(t, run).ends_with(forgets);
                let before = seen.fetch_add(usize::from(ours), std::sync::atomic::Ordering::SeqCst);
                (ours && before == 1).then(|| provision::Ran {
                    ended: provision::Ended::Exit(1),
                    stdout: Vec::new(),
                    said: String::new(),
                })
            });
        } else {
            f.fail(stop);
        }
        let done = run(&f, &w);
        assert!(done.is_err(), "{stop}: {:#?}", f.ran());
        assert!(f.ran().iter().any(|l| l.contains(stop)), "{:#?}", f.ran());
        let text = std::fs::read_to_string(&kept).unwrap_or_else(|e| panic!("{stop}: {e}"));
        let names: Vec<&str> = text.lines().filter_map(|l| l.split(' ').next()).collect();
        assert_eq!(names, MILLS.each_ref().map(|m| m.factory), "{stop}");
        std::fs::remove_file(&kept).unwrap();
    }
}

/// A user of a factory's sessions that is not apart from every other stops the
/// run: no file is written and no unit is started for it.
#[test]
fn a_user_that_is_not_apart_stops_the_run() {
    for mill in &MILLS {
        let w = rows_world();
        let f = with_users(first(&w));
        f.answer(&[&format!("apart {} ", mill.user())], 1, "");
        let Err(Stop::Failed(why)) = run(&f, &w) else {
            panic!("{}: the run did not stop", mill.factory);
        };
        assert!(why.contains(mill.factory), "{why}");
        let ran = f.ran();
        let unit = format!("put workshop:{UNITS}");
        let begun = |l: &String| l.contains(&unit) || l.contains("systemctl enable");
        assert!(!ran.iter().any(begun), "{ran:#?}");
    }
}
