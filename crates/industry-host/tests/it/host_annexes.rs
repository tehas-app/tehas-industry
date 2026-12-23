//! `industry_host::annexes`, what `industry status` lists of each annex
//! (#2272): the factories it is on for and its release from the
//! settings, whether it answered and when its view list last read from
//! the list's entry. Pure, so these call it with loaded settings and
//! entries made here.

use std::path::Path;

use industry_host::annexes;
use testing::TestDir;
use wire::view_list::Entry;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

fn append(path: &Path, text: &str) {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    std::fs::write(path, format!("{old}{text}")).unwrap();
}

/// The example settings with a workshop, Obeya registered with `release`
/// as its pin's table (none: industry runs no release of it), on for
/// every factory, and a second factory, acme-api, whose own list is
/// `api_list`.
fn settings(release: &str, api_list: &str) -> (TestDir, settings::Settings) {
    let root = TestDir::new("industry-host-annexes");
    let repo = root.join("settings");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    std::fs::write(
        &toml,
        format!(
            "{text}\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\", \"acme-api\"]\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
             annexes = [\"obeya\"]\n\
             \n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n{release}"
        ),
    )
    .unwrap();
    std::fs::write(repo.join("obeya-minisign.pub"), "a key\n").unwrap();
    let web = repo.join("factories/acme-web");
    append(&web.join("instance.env"), "");
    std::fs::write(
        web.join("millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
    let api = repo.join("factories/acme-api");
    copy(&web, &api);
    let env = std::fs::read_to_string(api.join("instance.env"))
        .unwrap()
        .replace("example-org/acme-web", "example-org/acme-api");
    std::fs::write(api.join("instance.env"), env).unwrap();
    append(&api.join("factory.toml"), api_list);
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("{:?}", p.0));
    (root, s)
}

const PINNED: &str = "\n[annex.obeya.release]\ntag = \"v1.1.0\"\nkey = \"obeya-minisign.pub\"\n";

fn entry(at: Option<i64>, fault: Option<&str>) -> Entry {
    Entry {
        part: settings::view::annex::NAME.to_owned(),
        views: Vec::new(),
        at,
        fault: fault.map(str::to_owned),
    }
}

/// A registered annex lists the factories it is on for, its release and,
/// from its list's entry, that it answered and when its list read.
#[test]
fn a_registered_annex_lists_its_factories_release_and_list() {
    let (_root, s) = settings(PINNED, "");
    let lists = [
        Entry {
            part: "acme-plant".to_owned(),
            ..entry(Some(5), Some("timeout"))
        },
        entry(Some(1_700_000_000), None),
    ];
    let listed = annexes(Some(&s), &lists, &[]);
    assert_eq!(
        listed,
        [wire::Annex {
            name: "obeya".to_owned(),
            factories: vec!["acme-api".to_owned(), "acme-web".to_owned()],
            release: Some("v1.1.0".to_owned()),
            reachable: Some(true),
            view_list_at: Some(1_700_000_000),
            fault: None,
            plugins: Vec::new(),
            plugins_fault: None,
            door_fault: None,
        }]
    );
}

/// A factory whose own list leaves the annex out is not one it is on for,
/// and an annex industry runs no release of says none.
#[test]
fn a_factory_off_and_no_pin_are_said() {
    let (_root, s) = settings("", "\n[workshop]\nannexes = []\n");
    let listed = annexes(Some(&s), &[entry(Some(10), Some("timeout"))], &[]);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].factories, ["acme-web"]);
    assert_eq!(listed[0].release, None);
    assert_eq!(listed[0].reachable, Some(false));
    assert_eq!(listed[0].view_list_at, Some(10));
    assert_eq!(listed[0].fault.as_deref(), Some("timeout"));
}

/// An annex its list holds no entry for says not known, never reachable;
/// the whole file's unreadable entry is not its entry.
#[test]
fn an_annex_with_no_entry_says_not_known() {
    let (_root, s) = settings(PINNED, "");
    for lists in [Vec::new(), vec![wire::view_list::unreadable()]] {
        let listed = annexes(Some(&s), &lists, &[]);
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].reachable, None, "{lists:?}");
        assert_eq!(listed[0].view_list_at, None, "{lists:?}");
        assert_eq!(listed[0].fault, None, "{lists:?}");
    }
}

/// Settings that register no annex list none, and no settings list none.
#[test]
fn no_annex_registered_lists_none() {
    let dir = testing::TestDir::new("annex-example");
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::copy_example(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &dir,
        settings::adapter_cert_set,
    );
    let example = settings::load(&dir).expect("the example loads");
    std::mem::forget(dir);
    assert!(annexes(Some(&example), &[entry(Some(1), None)], &[]).is_empty());
    assert!(annexes(None, &[entry(Some(1), None)], &[]).is_empty());
}

/// The plugins the command read of the annex's kept set are listed beside
/// the release: none, one, two, in the order the read gave them. A read
/// made under another annex's name is not this annex's plugins (#2527 A3);
/// `delivered` is what the caller gave, false for all of them today.
#[test]
fn kept_plugins_are_listed_beside_the_release() {
    let (_root, s) = settings(PINNED, "");
    let room = wire::AnnexPlugin {
        name: "room".to_owned(),
        digest: "a".repeat(64),
        delivered: false,
    };
    let board = wire::AnnexPlugin {
        name: "board".to_owned(),
        digest: "b".repeat(64),
        delivered: true,
    };
    let name = settings::view::annex::NAME.to_owned();
    let listed = annexes(Some(&s), &[], &[]);
    assert!(
        listed[0].plugins.is_empty(),
        "a set stood where none was read"
    );
    assert_eq!(listed[0].plugins_fault, None);
    let listed = annexes(Some(&s), &[], &[(name.clone(), Ok(vec![room.clone()]))]);
    assert_eq!(listed[0].plugins, vec![room.clone()]);
    assert_eq!(listed[0].plugins_fault, None);
    let listed = annexes(
        Some(&s),
        &[],
        &[(name.clone(), Ok(vec![board.clone(), room.clone()]))],
    );
    assert_eq!(listed[0].plugins, [board.clone(), room.clone()]);
    let listed = annexes(
        Some(&s),
        &[],
        &[("yard".to_owned(), Ok(vec![room.clone()]))],
    );
    assert!(
        listed[0].plugins.is_empty(),
        "another annex's read answered for this one"
    );
}

/// A kept set that did not read lists no plugins and carries its fault
/// in the view itself, so the view tells it from a release that embeds
/// nothing, whose fault is none (#2527 A3).
#[test]
fn a_set_that_did_not_read_is_a_fault_in_the_view() {
    let (_root, s) = settings(PINNED, "");
    let name = settings::view::annex::NAME.to_owned();
    let listed = annexes(Some(&s), &[], &[(name.clone(), Err("tampered".to_owned()))]);
    assert!(listed[0].plugins.is_empty(), "{listed:?}");
    assert_eq!(listed[0].plugins_fault.as_deref(), Some("tampered"));
    let listed = annexes(Some(&s), &[], &[(name, Ok(Vec::new()))]);
    assert!(listed[0].plugins.is_empty(), "{listed:?}");
    assert_eq!(listed[0].plugins_fault, None);
}
