//! What is said of a key that changes while a factory's create or upgrade is at
//! work, by the one who waits for that run and by `secrets set` and `unset`.

use industry_host::settings_phase_run as init;
use industry_host::{KeysBefore, Never, creds};
use provision::layout::Layout;

use crate::host_settings::{answers, facts, host, with_workshop};
use crate::secrets_lock::{Vault, put, text};

const SHARED: &str = "industry.env";
const OWN: &str = "acme-web.env";
const GATEWAY: &str = "INDUSTRY_GATEWAY_KEY_ACME_WEB";
const MCP: &str = "INDUSTRY_MCP_KEY_ACME_WEB";
const APP: &str = settings::ADAPTER_APP_KEY;
const OLD_APP: &str = settings::GITHUB_APP_KEY;
const WORKSHOPS: &str = "INDUSTRY_MODEL_TOKEN_MAIN";
const UNIT: &str = "industry-factory-create-acme-web-7.service";
/// The beginning of each line of [`BARE`].
const VALUE: &str = "bWFkZXVw";
/// Lines that are a value with no name, the last one refused as well.
const BARE: [&str; 4] = [
    "bWFkZXVwMQ==",
    "bWFkZXVwMg=",
    "bWFkZXVwMw=#",
    "bWFkZXVwNA=two words",
];

fn guide() -> String {
    let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/README.md");
    std::fs::read_to_string(at).unwrap()
}

/// The part of the guide under the heading that the last line of `said` names.
fn part(said: &[String]) -> String {
    let named = said.last().unwrap().split('"').nth(1).expect("a heading");
    let text = guide();
    let (_, rest) = text
        .split_once(&format!("\n### {named}\n"))
        .unwrap_or_else(|| panic!("the guide has no part called {named:?}"));
    let part = rest.split("\n##").next().unwrap();
    part.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A host whose acme-web is one of the chat's and goes through the gateway,
/// with a key of each kind.
fn chat() -> (testing::TestDir, Layout) {
    let (root, l) = host();
    with_workshop(&l);
    let _ = std::fs::remove_file(l.settings().join("factories/acme-web/models.json"));
    let all = format!(
        "GH_X=value-0\nGH_Y=value-0\n{GATEWAY}=value-0\n{MCP}=value-0\n{APP}=value-0\n\
         {WORKSHOPS}=value-0\n"
    );
    put(&l, SHARED, &all);
    (root, l)
}

/// `name` with `value` in `layer`, or without it.
fn now(l: &Layout, layer: &str, name: &str, value: Option<&str>) {
    let old = if l.credstore().join(layer).is_file() {
        text(l, layer)
    } else {
        String::new()
    };
    let start = format!("{name}=");
    let mut new: String = old
        .lines()
        .filter(|at| !at.starts_with(&start))
        .map(|at| format!("{at}\n"))
        .collect();
    if let Some(value) = value {
        new.push_str(&format!("{start}{value}\n"));
    }
    put(l, layer, &new);
}

/// What the one who waits says of a run in which `then` is done.
fn told(l: &Layout, op: &str, failed: bool, then: impl Fn(&Layout)) -> Vec<String> {
    let rest = ["factory", op, "acme-web"].map(str::to_owned);
    let r = Vault::new(l);
    let before =
        KeysBefore::of(&r, l, &l.settings(), &rest[1..]).expect("a run that hands keys over");
    then(l);
    let mut said = Vec::new();
    before.told(&r, l, failed, &mut |m: &str| said.push(m.to_owned()));
    let all = said.join("\n");
    assert!(!all.contains("value-"), "a value is said: {all}");
    said
}

/// Each kind of key that changed or went is named, with the harm and the part
/// of the guide to follow, which has a paragraph for that kind.
#[test]
fn a_key_changed_during_a_run_is_named_and_the_guide_has_its_paragraph() {
    let harm = "a new key is not at work in acme-web yet, and an old one, or one taken out, may \
                still open what it opened: follow \"A key that changed while a factory was created \
                or upgraded\" in deploy/README.md from its top";
    let gateway = "`INDUSTRY_GATEWAY_KEY_<PROJECT>`";
    let mcp = "`INDUSTRY_MCP_KEY_<PROJECT>`";
    for (name, shown, steps) in [
        ("GH_X", "GH_X", ["the gateway key or any other name"; 2]),
        (
            GATEWAY,
            GATEWAY,
            [gateway, "or took out the gateway key, look"],
        ),
        (MCP, MCP, [mcp, "or took out the MCP key"]),
        (APP, "the app's key", ["or took out the app's key"; 2]),
    ] {
        for op in ["create", "upgrade"] {
            for (value, what) in [(Some("value-1"), "changed"), (None, "taken out")] {
                let (_root, l) = chat();
                let said = told(&l, op, false, |l| now(l, SHARED, name, value));
                let line = format!("{what} while this ran: {shown}");
                assert_eq!(said, [line, harm.to_owned()], "{op}");
                let part = part(&said);
                for step in steps {
                    assert!(
                        part.contains(step),
                        "{name}: no {step:?} in the guide's part"
                    );
                }
            }
        }
    }
    // More than one is still one line for each of the two.
    let (_root, l) = chat();
    let said = told(&l, "create", true, |l| {
        now(l, SHARED, "GH_X", None);
        now(l, SHARED, MCP, None);
        now(l, SHARED, APP, Some("value-1"));
        now(l, SHARED, "GH_NEW", Some("value-1"));
    });
    assert_eq!(
        said,
        [
            // A run that failed said itself what to do.
            "the run failed, and keys changed too: the guide below says which to mend first",
            "changed while this ran: GH_NEW, the app's key",
            &format!("taken out while this ran: GH_X, {MCP}"),
            harm,
        ]
    );
    // The guide sends that person back to the run's own words.
    let back = "If the create or the upgrade failed, do what it said and run it again";
    assert!(
        part(&said).contains(back),
        "not in the guide's part: {back:?}"
    );
}

/// The app's key of a factory with an app of its own is that one, and a factory
/// behind the gateway's adapter holds none.
#[test]
fn the_apps_key_is_the_one_that_the_factory_holds() {
    let own = "\n[adapter]\napp_id = 77\nslug = \"acme-web\"\n";
    for (last, tag, name, tells) in [
        (own, "v2.3.0", APP, false),
        (own, "v2.3.0", settings::FACTORY_APP_KEY, true),
        // The settings name its client pair, which an older one does not take.
        ("", "v2.3.0", APP, false),
        ("", "v2.0.0", APP, true),
    ] {
        let (_root, l) = chat();
        let file = l.settings().join("factories/acme-web/factory.toml");
        let old = std::fs::read_to_string(&file).unwrap();
        let old = old.replace("tag = \"v2.0.0-rc.1\"", &format!("tag = \"{tag}\""));
        std::fs::write(&file, format!("{old}{last}")).unwrap();
        settings::load(&l.settings()).map(drop).unwrap();
        now(&l, OWN, settings::FACTORY_APP_KEY, Some("value-0"));
        let layer = if name == APP { SHARED } else { OWN };
        let said = told(&l, "create", false, |l| {
            now(l, layer, name, Some("value-1"))
        });
        let line = "changed while this ran: the app's key";
        assert_eq!(said.first().is_some_and(|m| m == line), tells, "{said:?}");
        assert_eq!(said.is_empty(), !tells, "{said:?}");
    }
}

/// What stands on a line that may be a value with no name is in no output, no
/// error and no argument of a command that names keys.
#[test]
fn no_command_shows_a_line_that_may_be_a_value() {
    for bare in BARE {
        let (_root, l) = chat();
        let mut all = text(&l, SHARED);
        let n = all.lines().count() + 1;
        all.push_str(&format!("{bare}\n"));
        put(&l, OWN, &format!("{bare}\n"));
        type Runs<'a> = &'a dyn Fn(&Vault, &mut dyn FnMut(&str)) -> Result<(), String>;
        let s = settings::load(&l.settings()).unwrap();
        let commands: [(&str, Runs); 8] = [
            ("list", &|r, say| {
                let say = std::cell::RefCell::new(say);
                creds::list(
                    r,
                    &l,
                    None,
                    &mut |m: &str| say.borrow_mut()(m),
                    &mut |m: &str| say.borrow_mut()(m),
                )
            }),
            ("set", &|r, say| {
                creds::set(r, &l, None, "GH_X", "value-1", &mut |m: &str| say(m))
            }),
            ("unset", &|r, say| {
                creds::unset(r, &l, None, None, &["GH_X"], &mut |m: &str| say(m))
            }),
            ("unset, not there", &|r, say| {
                creds::unset(r, &l, None, None, &["GH_NONE"], &mut |m: &str| say(m))
            }),
            ("unset --line", &|r, say| {
                creds::unset_line(r, &l, None, None, n, &mut |m: &str| say(m))
            }),
            ("renew", &|r, say| {
                creds::renew(r, &l, &s, "acme-web", &mut |m: &str| say(m))
            }),
            ("init", &|r, say| {
                let say = &mut |m: &str| say(m);
                init(r, &l, &answers(), &facts(), &mut Never, say).map(drop)
            }),
            ("doctor", &|r, say| {
                industry_host::doctor(r, &l, &s, &mut |m: &str| say(m))
                    .map_err(|all| all.join("\n"))
            }),
        ];
        for (command, runs) in commands {
            put(&l, SHARED, &all);
            let r = Vault::new(&l);
            r.h.answer(
                "systemctl list-units",
                0,
                &format!("{UNIT} loaded active running x\n"),
            );
            let mut said = Vec::new();
            if let Err(e) = runs(&r, &mut |m: &str| said.push(m.to_owned())) {
                said.push(e);
            }
            assert!(!said.is_empty(), "{command} said nothing");
            let out = format!("{}\n{}", said.join("\n"), r.asked.borrow().join("\n"));
            assert!(!out.contains(VALUE), "{command} shows {bare}: {out}");
        }
        // The one who waits for a create, when that line comes, changes or goes.
        for (before, after, what) in [
            (None, Some(bare.to_owned()), "changed"),
            (
                Some(bare.to_owned()),
                Some(format!("{VALUE}bmV3==")),
                "changed",
            ),
            (Some(bare.to_owned()), None, "taken out"),
        ] {
            for (layer, rest) in [(SHARED, "GH_X=value-0\n"), (OWN, "")] {
                let (_root, l) = chat();
                let with = |line: &Option<String>| match line {
                    Some(line) => format!("{rest}{line}\n"),
                    None => rest.to_owned(),
                };
                put(&l, layer, &with(&before));
                let said = told(&l, "create", false, |l| put(l, layer, &with(&after)));
                let line = format!("{what} while this ran: a line with no name in {layer}");
                assert_eq!(said[0], line, "{bare}");
                assert!(!said.join("\n").contains(VALUE), "{said:?}");
            }
        }
    }
    assert!(
        part(&["\"A key that changed while a factory was created or upgraded\"".to_owned()])
            .contains("For a line with no name")
    );
}

/// Nothing is said of a run whose keys are as they were, of a key that no
/// factory is given, of one the factory's own layer sets over the change, of the
/// app's key under its other name, of the gateway's where the factory has models
/// of its own, and of the chat's where the chat does not read it.
#[test]
fn a_change_that_is_not_the_factorys_says_nothing() {
    type Change<'a> = &'a dyn Fn(&Layout);
    let changes: [Change; 8] = [
        &|_| {},
        &|l| now(l, SHARED, WORKSHOPS, Some("value-1")),
        &|l| now(l, SHARED, "INDUSTRY_GATEWAY_KEY_OTHER", Some("value-1")),
        &|l| now(l, SHARED, "GH_OWN", Some("value-1")),
        &|l| now(l, SHARED, "GH_OWN", None),
        &|l| {
            now(l, SHARED, OLD_APP, Some("value-0"));
            now(l, SHARED, APP, None);
        },
        &|l| now(l, SHARED, GATEWAY, Some("value-1")),
        &|l| now(l, SHARED, MCP, Some("value-1")),
    ];
    for (i, change) in changes.into_iter().enumerate() {
        let (_root, l) = chat();
        if i == 6 {
            let own = l.settings().join("factories/acme-web/models.json");
            std::fs::write(own, r#"{"providers":{}}"#).unwrap();
        }
        if i == 7 {
            let toml = l.settings().join("industry.toml");
            let text = std::fs::read_to_string(&toml).unwrap();
            let (without, _) = text.split_once("\n[workshop]").unwrap();
            std::fs::write(&toml, without).unwrap();
        }
        now(&l, OWN, "GH_OWN", Some("value-0"));
        now(&l, SHARED, "GH_OWN", Some("value-2"));
        assert_eq!(
            told(&l, "create", false, change),
            Vec::<String>::new(),
            "{i}"
        );
    }
}

#[test]
fn secrets_that_do_not_read_after_a_run_are_said() {
    let (_root, l) = chat();
    let said = told(&l, "create", false, |l| {
        std::fs::write(l.credstore().join(SHARED), "value-1").unwrap();
    });
    let why = "could not see whether a key changed while this ran: cannot decrypt industry.env";
    let end = "; if one did, follow \"A key that changed while a factory was created or upgraded\" \
               in deploy/README.md";
    assert!(
        said.len() == 1 && said[0].starts_with(why) && said[0].ends_with(end),
        "{said:?}"
    );
}

/// Each change of a layer names the runs at work that may have read it before,
/// asked once the change is made, and no value. Where that cannot be told, it is
/// said.
#[test]
fn a_change_names_the_run_that_is_at_work() {
    type Runs<'a> = &'a dyn Fn(&Vault, &Layout, &mut dyn FnMut(&str)) -> Result<(), String>;
    let runs: [Runs; 3] = [
        &|r, l, say| creds::set(r, l, None, "GH_X", "value-1", &mut |m: &str| say(m)),
        &|r, l, say| creds::unset(r, l, None, None, &["GH_X"], &mut |m: &str| say(m)),
        &|r, l, say| creds::unset_line(r, l, None, None, 7, &mut |m: &str| say(m)),
    ];
    let line = format!(
        "{UNIT} is at work and may hand out the keys as they were: the command that waits for it \
         says at its end whether a key of that factory changed, and what to do. If nobody waits for it any more, look at \"A key that changed \
         while a factory was created or upgraded\" in deploy/README.md once it has ended"
    );
    for runs in runs {
        for (status, units, says) in [
            (
                0,
                format!("{UNIT} loaded active running x\n"),
                Some(line.as_str()),
            ),
            (0, String::new(), None),
            (
                1,
                String::new(),
                Some("whether a create or an upgrade of a factory is at work is not"),
            ),
        ] {
            let (_root, l) = chat();
            let old = format!("{}{}\n", text(&l, SHARED), BARE[0]);
            put(&l, SHARED, &old);
            let r = Vault::new(&l);
            r.h.answer("systemctl list-units", status, &units);
            let at = l.clone();
            r.meets("systemctl list-units", move || {
                assert_ne!(text(&at, SHARED), old, "asked before the change");
            });
            let mut said = Vec::new();
            runs(&r, &l, &mut |m: &str| said.push(m.to_owned())).unwrap();
            let all = said.join("\n");
            assert!(!all.contains("value-") && !all.contains(VALUE), "{all}");
            said.retain(|m| m.contains("at work"));
            assert_eq!(said.len(), usize::from(says.is_some()), "{said:?}");
            assert!(
                says.is_none_or(|says| said[0].starts_with(says)),
                "{said:?}"
            );
        }
    }
    // A factory's own layer is read by that factory's runs alone.
    let (_root, l) = chat();
    let r = Vault::new(&l);
    creds::set(
        &r,
        &l,
        Some("acme-web"),
        "GH_Z",
        "value-1",
        &mut |_: &str| {},
    )
    .unwrap();
    let asked = "systemctl list-units --plain --no-legend --full \
                 industry-factory-create-acme-web-[0-9]*.service \
                 industry-factory-upgrade-acme-web-[0-9]*.service";
    assert!(r.asked.borrow().iter().any(|a| a == asked), "{:?}", r.asked);
}
