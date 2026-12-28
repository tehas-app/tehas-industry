//! What `doctor` says of the MCP keys that the workshop's container has for
//! the chats, beside those of the host and of each factory. The machines run
//! the very commands they are asked, on files of the test's own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use industry_host::{check_run, doctor};
use provision::layout::Layout;
use provision::{
    Bound, Call, Ended, GuestPath, Install, MachineName, Machines as _, Note, Op, Presence, Ran,
    Service, Target, Times, Who, install_read, install_write, times_out,
};
use service_containers::workshop::{Mill, SECRETS, USER};

use crate::common::Host;
use crate::host_init::ready;

const OLD: &str = "of-before-0123456789abcdefghijklmnop";
const NEW: &str = "of-now-0123456789abcdefghijklmnopqrs";
const BOTH: [&str; 2] = ["acme-web", "acme-api"];
const WORKSHOP: Target = Target::Service(Service::Workshop);

/// What else the settings want in the shared layer.
const REST: [&str; 8] = [
    "INDUSTRY_ADAPTER_APP_KEY",
    "INDUSTRY_ADAPTER_CLIENT_ID",
    "INDUSTRY_ADAPTER_CLIENT_SECRET",
    "INDUSTRY_MODEL_TOKEN_MAIN",
    "INDUSTRY_MODEL_TOKEN_BACKUP",
    "INDUSTRY_GATEWAY_KEY_ACME_WEB",
    "INDUSTRY_GATEWAY_KEY_ACME_API",
    "INDUSTRY_GATEWAY_KEY_MILLWRIGHT",
];

fn key(factory: &str, of: &str) -> String {
    format!("{factory}-{of}")
}

fn sum(key: &str) -> String {
    settings::view::annex::sha256sum_of(format!("mcp/{key}").as_bytes())
}

/// How the workshop's container answers what it is asked of a key.
type Answer = Arc<Mutex<Option<(i32, String)>>>;

/// What stands in the place of a copy, and what puts it there.
type Odd<'a> = (&'a str, &'a dyn Fn(&Path));

/// A host with two factories in the chat, each with the key of now, which
/// its machine has too, from an install that ended.
struct Chats {
    root: testing::TestDir,
    l: Layout,
    h: Host,
    answer: Answer,
    users: Arc<Mutex<Vec<String>>>,
}

fn factory(name: &str) -> Target {
    Target::Factory(MachineName::new(name).unwrap())
}

fn sh(args: &[String]) -> Ran {
    let out = std::process::Command::new("timeout")
        .args(["10", "sh"])
        .args(args)
        .output()
        .unwrap();
    assert_ne!(out.status.code(), Some(124), "the question does not end");
    Ran {
        ended: out.status.code().map_or(Ended::Signal, Ended::Exit),
        stdout: out.stdout,
        said: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

impl Chats {
    fn new() -> Chats {
        let (root, l, h) = ready();
        let web = l.settings().join("factories/acme-web");
        std::fs::write(web.join("millwright.env"), "").unwrap();
        let api = l.settings().join("factories/acme-api");
        testing::copy_tree(&web, &api);
        let at = api.join("instance.env");
        let env = std::fs::read_to_string(&at).unwrap();
        let env = env.replace("example-org/acme-web", "example-org/acme-api");
        std::fs::write(&at, env).unwrap();
        let toml = l.settings().join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let chat = "[workshop]\nlisten = \"127.0.0.1:8490\"\n\
                    factories = [\"acme-web\", \"acme-api\"]\n\
                    model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
        std::fs::write(&toml, format!("{text}\n{chat}")).unwrap();

        let mut users: Vec<String> = BOTH.iter().map(|f| Mill::of(f).user()).collect();
        users.push(USER.to_owned());
        let of = Chats {
            root,
            l,
            h,
            answer: Arc::default(),
            users: Arc::new(Mutex::new(users)),
        };
        for own in ["millwright.env", "acme-web.env", "acme-api.env"] {
            of.layer(own, &[]);
        }
        of.layer("industry.env", &BOTH.map(|f| (f, NEW)));
        of.h.port().machine(&WORKSHOP, Presence::Running);
        let whole = GuestPath::new("/var/lib/industry-workshop.applied").unwrap();
        of.h.port().file(&WORKSHOP, &whole, b"ab\n");
        for f in BOTH {
            of.h.port().machine(&factory(f), Presence::Running);
            install_write(&of.h, f, &Install::Done("v3.0.0".to_owned())).unwrap();
            of.has(f, NEW);
            of.chat_has(f, NEW);
        }
        of.machines();
        of
    }

    /// The machines run what they are asked of a key on the test's own files.
    fn machines(&self) {
        let root = self.root.path().join("machines");
        let (answer, users) = (self.answer.clone(), self.users.clone());
        self.h.port().guest(move |on, run, _, _| {
            let args = run.cmd.args();
            if *on == WORKSHOP && args.first().is_some_and(|a| a == "passwd") {
                let users = users.lock().unwrap();
                let line = |u: &String| format!("{u}:x:900:900::/:/usr/sbin/nologin\n");
                return Some(Ran {
                    ended: Ended::Exit(0),
                    stdout: users.iter().map(line).collect::<String>().into_bytes(),
                    said: String::new(),
                });
            }
            // No run of a create is on its way.
            if *on == WORKSHOP && args.first().is_some_and(|a| a == "-e") {
                return Some(Ran {
                    ended: Ended::Exit(1),
                    stdout: Vec::new(),
                    said: String::new(),
                });
            }
            let at = args.iter().position(|a| {
                a.ends_with("/.config/tehas/env")
                    || a.starts_with('/') && a.contains("INDUSTRY_MCP_KEY_")
            })?;
            let Who::User { name, .. } = &run.who else {
                panic!("a key is read as root");
            };
            if *on == WORKSHOP {
                let own = args[at].starts_with(SECRETS);
                assert_eq!(name.as_str() == USER, own, "{}: {name:?}", args[at]);
                if let Some((status, said)) = answer.lock().unwrap().clone() {
                    return Some(Ran {
                        ended: Ended::Exit(status),
                        stdout: said.into_bytes(),
                        said: format!("{NEW} said"),
                    });
                }
            }
            let mut args = args.to_vec();
            args[at] = format!("{}/{}{}", root.display(), on.name(), args[at]);
            Some(sh(&args))
        });
    }

    /// The factories' keys in a layer.
    fn layer(&self, layer: &str, keys: &[(&str, &str)]) {
        let line =
            |(f, of): &(&str, &str)| format!("{}={}\n", settings::mcp_key_env(f), key(f, of));
        let mut text: String = keys.iter().map(line).collect();
        if layer == "industry.env" {
            let value = |name| format!("{name}=value-of-{name}-0123456789abcdef\n");
            text.extend(REST.map(value));
        }
        let at = self.l.credstore().join(layer);
        let command = format!("systemd-creds decrypt {}", at.display());
        self.h.answer(&command, 0, &text);
    }

    fn put(&self, on: &str, path: &str, text: &str) -> PathBuf {
        let at = format!("{}/machines/{on}{path}", self.root.path().display());
        let at = PathBuf::from(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, text).unwrap();
        at
    }

    /// The machine of `f` has its key `of`.
    fn has(&self, f: &str, of: &str) {
        let s = settings::load(&self.l.settings()).unwrap();
        let settings::Backend::Incus { user, .. } = &s.backend;
        let text = format!("TEHAS_MCP=1\nTEHAS_MCP_KEYS={}\n", key(f, of));
        let at = format!("/home/{user}/.config/tehas/env");
        self.put(factory(f).name(), &at, &text);
    }

    /// The two copies of the key of `f` in the workshop's container.
    fn copies(&self, f: &str) -> [String; 2] {
        let name = settings::mcp_key_env(f);
        [SECRETS.to_owned(), Mill::of(f).keys()].map(|folder| format!("{folder}/{name}"))
    }

    fn chat_has(&self, f: &str, of: &str) -> [PathBuf; 2] {
        let text = format!("{}\n", key(f, of));
        self.copies(f)
            .map(|at| self.put(WORKSHOP.name(), &at, &text))
    }

    /// The host's record of the keys from before.
    fn record(&self) {
        let line = |f: &str| format!("{f} {}\n", sum(&key(f, OLD)));
        let at = self.l.root.join("var/lib/industry-chat-keys");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, BOTH.map(line).concat()).unwrap();
    }

    /// What `doctor` fails with and what it says, of the MCP keys alone. No
    /// key and no sum of one is in anything said or asked, here or in the
    /// check an upgrade ends with, which says nothing of them.
    fn doctor(&self) -> (Vec<String>, Vec<String>) {
        let s = settings::load(&self.l.settings()).unwrap();
        let mut said = Vec::new();
        let done = doctor(&self.h, &self.l, &s, &mut |x: &str| said.push(x.to_owned()));
        let ends = said.last().cloned().unwrap_or_default();
        let mut failed = done.err().unwrap_or_default();
        let of_any = !failed.is_empty();
        let mut check = Vec::new();
        let done = check_run(&self.h, &self.l, &s, &mut |x: &str| {
            check.push(x.to_owned())
        });
        check.extend(done.err().unwrap_or_default());
        let asked = self.h.port().calls();
        let asked = asked.iter().map(|c| format!("{c:?}"));
        let ran = self.h.calls.borrow().clone();
        for line in asked.chain(ran).chain(said.clone()).chain(failed.clone()) {
            for of in BOTH.iter().flat_map(|f| [key(f, OLD), key(f, NEW)]) {
                assert!(!line.contains(&of), "a key is shown");
                assert!(!line.contains(&sum(&of)), "a sum of a key is shown");
            }
            assert!(!line.contains(NEW), "an answer is quoted");
        }
        let of_a_key = |x: &String| x.contains("MCP key");
        assert!(!check.iter().any(of_a_key), "{check:#?}");
        let down = |x: &String| x.starts_with("nobody answers people: ");
        let of_the_workshop = said.iter().any(|x| of_a_key(x) || down(x));
        said.retain(of_a_key);
        failed.retain(of_a_key);
        let but = "the check passed, but for what it says of the workshop above";
        match (of_any, of_the_workshop) {
            (true, _) => {}
            (false, false) => assert_eq!(ends, "the check passed"),
            (false, true) => assert_eq!(ends, but),
        }
        (failed, said)
    }
}

fn forgotten(f: &str) -> String {
    format!(
        "factory {f}: its new MCP key is installed, and its chat does not have it, so the chat \
         does not read the factory's records: sudo industry workshop create"
    )
}

fn not_known(f: &str, why: &str) -> String {
    format!("whether the chat of {f} has its factory's MCP key is not known: {why}")
}

fn none() -> (Vec<String>, Vec<String>) {
    (Vec::new(), Vec::new())
}

/// After the last factory's upgrade the chats have the keys of before until
/// `workshop create`, and `doctor` fails with that command for each, with a
/// record of the keys of before and without one. After the create it is silent.
#[test]
fn a_create_that_is_still_to_come_after_the_last_factory_is_named() {
    for record in [true, false] {
        let c = Chats::new();
        if record {
            c.record();
        }
        assert_eq!(c.doctor(), none(), "each has the key of now");
        BOTH.iter().for_each(|f| drop(c.chat_has(f, OLD)));
        let both = BOTH.iter().map(|f| forgotten(f)).collect();
        assert_eq!(c.doctor(), (both, Vec::new()), "record: {record}");
        c.chat_has("acme-web", NEW);
        let one = vec![forgotten("acme-api")];
        assert_eq!(c.doctor(), (one, Vec::new()), "record: {record}");
        c.chat_has("acme-api", NEW);
        assert_eq!(c.doctor(), none(), "after the create");
    }
}

/// A `create` that was cut between the files of a key leaves one of the two
/// copies as it was, or not there: it is named as well.
#[test]
fn a_create_that_was_cut_between_the_copies_is_named() {
    let name = (vec![forgotten("acme-api")], Vec::new());
    for copy in [0, 1] {
        let c = Chats::new();
        let at = c.chat_has("acme-api", NEW)[copy].clone();
        std::fs::write(&at, format!("{}\n", key("acme-api", OLD))).unwrap();
        assert_eq!(c.doctor(), name, "copy {copy} of before");
        std::fs::remove_file(&at).unwrap();
        assert_eq!(c.doctor(), name, "copy {copy} not there");
    }
}

/// While a factory's new key is not installed, the first command is its
/// upgrade, and the create comes after it.
#[test]
fn a_key_that_is_not_installed_names_the_upgrade_first() {
    for record in [true, false] {
        let c = Chats::new();
        if record {
            c.record();
        }
        c.has("acme-api", OLD);
        c.chat_has("acme-api", OLD);
        let begun = Install::Begun("v3.0.0".to_owned());
        install_write(&c.h, "acme-api", &begun).unwrap();
        let (failed, said) = c.doctor();
        let [line] = &failed[..] else {
            panic!("{failed:#?}");
        };
        let then = "the old one goes on working: sudo industry factory upgrade acme-api, and \
                    after the last one sudo industry workshop create";
        assert!(line.ends_with(then), "{line}");
        assert_eq!(said, [""; 0]);
        let done = Install::Done("v3.0.0".to_owned());
        install_write(&c.h, "acme-api", &done).unwrap();
        let (failed, _) = c.doctor();
        assert_eq!(failed.len(), 1, "{failed:#?}");
        assert!(failed[0].contains("the factory does not have it: sudo industry factory drain"));
    }
}

/// A container that is stopped or does not tell leaves it open: that is said
/// and fails nothing, and no answer is quoted.
#[test]
fn a_container_that_does_not_tell_is_said_and_fails_nothing() {
    let all = |why: &str| (Vec::new(), BOTH.map(|f| not_known(f, why)).to_vec());
    let which = all("the workshop's container does not say which key it has");
    let c = Chats::new();
    BOTH.iter().for_each(|f| drop(c.chat_has(f, OLD)));
    for (status, said) in [
        (0, String::new()),
        (0, format!("{NEW}\n")),
        (0, format!("{}  -\n", "z".repeat(64))),
        (0, format!("{}  -\n", "a".repeat(65))),
        (0, "\u{fffd}".repeat(64)),
        (1, format!("{}  -\n", sum(&key("acme-web", NEW)))),
        (124, String::new()),
    ] {
        *c.answer.lock().unwrap() = Some((status, said.clone()));
        assert_eq!(c.doctor(), which, "{status}: {said:?}");
    }
    *c.answer.lock().unwrap() = None;
    c.users.lock().unwrap().clear();
    let users = all("the workshop's container does not say which users it has");
    assert_eq!(c.doctor(), users);
    c.h.port().machine(&WORKSHOP, Presence::Stopped);
    let stopped = all("the workshop's container does not run");
    assert_eq!(c.doctor(), stopped);
    c.record();
    assert_eq!(c.doctor(), stopped, "with a record");
    c.h.port().machine(&WORKSHOP, Presence::Missing);
    assert_eq!(c.doctor(), none(), "there is no container");
}

/// A link in the place of a copy is not followed, also to a file with the
/// very key, and what is no file is not opened.
#[test]
fn a_link_or_an_odd_file_in_the_place_of_a_key_is_not_read() {
    let why = "the workshop's container does not say which key it has";
    let open = (Vec::new(), vec![not_known("acme-web", why)]);
    let link = |at: &Path| {
        let real = at.with_extension("real");
        std::fs::write(&real, format!("{}\n", key("acme-web", NEW))).unwrap();
        std::os::unix::fs::symlink(real, at).unwrap();
    };
    let nowhere = |at: &Path| std::os::unix::fs::symlink("/nowhere", at).unwrap();
    let fifo = |at: &Path| {
        let made = std::process::Command::new("mkfifo").arg(at).status();
        assert!(made.unwrap().success());
    };
    let folder = |at: &Path| std::fs::create_dir(at).unwrap();
    let empty = |at: &Path| std::fs::write(at, "").unwrap();
    let odd: [Odd; 5] = [
        ("a link", &link),
        ("a link to nothing", &nowhere),
        ("a pipe", &fifo),
        ("a folder", &folder),
        ("an empty file", &empty),
    ];
    for copy in [0, 1] {
        for (what, make) in odd {
            let c = Chats::new();
            let at = c.chat_has("acme-web", NEW)[copy].clone();
            std::fs::remove_file(&at).unwrap();
            make(&at);
            assert_eq!(c.doctor(), open, "{what}, copy {copy}");
        }
    }
}

/// The chat's key is held to the layers `workshop create` reads. A factory with
/// another in its own layer is not named for a create that would change nothing.
/// A container whose sessions have one user still is asked for the workshop's
/// copy alone, and a factory that is not in the chat is not looked at.
#[test]
fn each_chat_is_held_to_what_a_create_would_give_it() {
    let c = Chats::new();
    let own = "own-0123456789abcdefghijklmnopqrstuv";
    c.layer("acme-api.env", &[("acme-api", own)]);
    c.has("acme-api", own);
    assert_eq!(c.doctor(), none(), "a key of its own");
    c.chat_has("acme-api", OLD);
    assert_eq!(c.doctor(), (vec![forgotten("acme-api")], Vec::new()));

    let c = Chats::new();
    c.users.lock().unwrap().retain(|u| u == USER);
    for f in BOTH {
        std::fs::remove_file(&c.chat_has(f, NEW)[1]).unwrap();
    }
    assert_eq!(c.doctor(), none(), "one user for all");
    c.put(
        WORKSHOP.name(),
        &c.copies("acme-web")[0],
        &key("acme-web", OLD),
    );
    assert_eq!(c.doctor(), (vec![forgotten("acme-web")], Vec::new()));

    let c = Chats::new();
    c.chat_has("acme-api", OLD);
    let toml = c.l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = text.replace("[\"acme-web\", \"acme-api\"]", "[\"acme-web\"]");
    std::fs::write(&toml, text).unwrap();
    assert_eq!(c.doctor(), none(), "not in the chat");
    let name = settings::mcp_key_env("acme-api");
    let asks = |call: &Call| format!("{call:?}").contains(&name);
    assert!(c.h.port().never(asks), "a factory without a chat is asked");
}

/// Of a copy no more is read than its first 4096 bytes, however long the file
/// is, and the question has a limit in the container under the host's own.
#[test]
fn a_copy_is_read_to_a_cap_and_within_a_limit() {
    let c = Chats::new();
    let of = "k".repeat(4096 - key("acme-web", "").len());
    c.layer("industry.env", &[("acme-web", &of), ("acme-api", NEW)]);
    c.has("acme-web", &of);
    for at in c.chat_has("acme-web", &of) {
        let long = format!("{}{}", key("acme-web", &of), "x".repeat(4096));
        std::fs::write(at, long).unwrap();
    }
    assert_eq!(c.doctor(), none(), "read past the cap");
    let mut asked = 0;
    for call in c.h.port().calls() {
        let Call::Exec(_, run, _) = call else {
            continue;
        };
        if run
            .cmd
            .args()
            .iter()
            .any(|a| a.contains("INDUSTRY_MCP_KEY_"))
        {
            let Bound::Within(bound) = run.within;
            assert!(run.guest_limit.is_some_and(|limit| limit < bound));
            asked += 1;
        }
    }
    assert_eq!(asked, 4, "two copies of each");
}

/// Where the record of the install does not read, and the factory was in no
/// record of keys, that is said and fails nothing.
#[test]
fn an_install_record_that_does_not_read_leaves_it_open() {
    let c = Chats::new();
    c.chat_has("acme-api", OLD);
    let of = MachineName::new("acme-api").unwrap();
    c.h.port().set_note(&of, Note::Install, "odd").unwrap();
    let why = install_read(&c.h, "acme-api").unwrap_err();
    let open = (Vec::new(), vec![not_known("acme-api", &why)]);
    assert_eq!(c.doctor(), open);
}

/// Where the factory was in no record and its machine does not answer, nothing
/// fails that did not before.
#[test]
fn a_factory_that_does_not_answer_leaves_it_open() {
    let c = Chats::new();
    c.chat_has("acme-api", OLD);
    c.h.port().machine(&factory("acme-api"), Presence::Stopped);
    let why = "the factory does not say which key it has";
    let open = (Vec::new(), vec![not_known("acme-api", why)]);
    assert_eq!(c.doctor(), open);
    // Nothing else on this host fails.
    let s = settings::load(&c.l.settings()).unwrap();
    doctor(&c.h, &c.l, &s, &mut |_: &str| {}).unwrap();
    c.h.port()
        .fail(Op::State, Times::Always, times_out(Op::State));
    let (failed, said) = c.doctor();
    assert_eq!(failed, [""; 0]);
    assert_eq!(said.len(), 2, "{said:#?}");
}
