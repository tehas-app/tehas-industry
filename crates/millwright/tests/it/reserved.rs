//! `scripts/reserved`, the issues a factory's millwright leaves alone. The
//! cases run the script as callers do: it loads the settings with
//! `mw-env.sh` and hands the verb to `industry-millwright reserved`, which
//! reads a person's hold from a fake GitHub.

use crate::github_reach;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use millwright::{NotDropped, ReservedSettings, added, reserved_dropped, rewritten, settings};
use port_site::testing::Hosts;
use tehas_ports::fake::{BoardOp, Fault, IdentityOp, Op, World};
use tehas_ports::{AccountKind, Item, Site, Standing, TicketKey};
use testing::TestDir;
use testing::fake_http::{Answer, Fake};

use crate::seam;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/reserved")
}

/// A factory's folder and the fake GitHub its runs reach, whose address is
/// in the folder's `api`.
struct Factory {
    dir: TestDir,
    _fake: Fake,
}

impl std::ops::Deref for Factory {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.dir
    }
}

/// A factory whose local file names a shared settings folder. The shared
/// list holds 5 and the range 10-12; the local file sets none.
fn factory() -> Factory {
    let dir = TestDir::new("mw-reserved");
    std::fs::create_dir_all(dir.join("shared")).unwrap();
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(
        dir.join("local.env"),
        format!(
            "MW_INDUSTRY=i1\nMW_FACTORY=s1\nMW_REPO=o/local\nMW_SETTINGS_DIR={}\n",
            dir.join("shared").display()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("shared/millwright.env"),
        "MW_REPO=o/shared\nMW_ADAPTER=tehas\nMW_RESERVED=\"5 10-12\"\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_industry-millwright"),
        dir.join("bin/industry-millwright"),
    )
    .unwrap();
    // Logs each query's variables; fails when `fail` exists; answers the
    // issue from held-<n>.json when there is one, else with no comment.
    github_reach::gh_on_path(&dir.join("bin"));
    let d = dir.to_path_buf();
    let fake = testing::fake_http::start_with(move |a| {
        let v: serde_json::Value = serde_json::from_str(&a.body).unwrap_or_default();
        let v = &v["variables"];
        let line = format!(
            "owner={} name={} number={}\n",
            v["owner"].as_str().unwrap_or_default(),
            v["name"].as_str().unwrap_or_default(),
            v["number"]
        );
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(d.join("gh.log"))
                .unwrap();
            f.write_all(line.as_bytes()).unwrap();
        }
        if d.join("fail").exists() {
            return github_reach::graphql(None);
        }
        let held = d.join(format!("held-{}.json", v["number"]));
        let free = || {
            let n = v["number"].as_u64().unwrap_or(1);
            Ok::<_, std::io::Error>(github_reach::work_item(n, &[]).to_string())
        };
        let text = std::fs::read_to_string(&held).or_else(|_| free()).unwrap();
        Answer::new(200, github_reach::of_repo(&text, v).to_string())
    });
    std::fs::write(dir.join("api"), &fake.url).unwrap();
    Factory { dir, _fake: fake }
}

/// The world behind the seam host of these laws: `o/local`, the listed
/// numbers open with no hold, `held` carrying alice's live hold.
fn world(numbers: &[u64], held: Option<u64>) -> World {
    let (text, marker) = queue::ticket::hold("alice", "wait for the design", &[]);
    let w =
        World::new()
            .named("o/local")
            .with_account("alice", AccountKind::Person, Standing::Read);
    numbers.iter().copied().chain(held).fold(w, |w, n| {
        w.ticket(n, |t| {
            let t = t.title("t");
            if Some(n) == held {
                t.comment_marked("alice", &text, vec![marker.clone()])
            } else {
                t
            }
        })
    })
}

/// The sites of `w` as the one repository these laws ask for.
fn serve(w: &World, faults: &[(Op, Fault)]) -> Hosts {
    let site: Arc<dyn Site> = seam::faulty(w, faults);
    Hosts::of(&[("o/local", site)])
}

fn run_with(dir: &Path, path: &str, args: &[&str]) -> Output {
    Command::new("bash")
        .arg(script())
        .args(args)
        .env_clear()
        .env("HOME", dir)
        .env("PATH", path)
        .env("MW_FACTORY_FILE", dir.join("local.env"))
        .env(
            "MW_GITHUB_API",
            std::fs::read_to_string(dir.join("api")).unwrap(),
        )
        .output()
        .unwrap()
}

fn run(dir: &Path, args: &[&str]) -> Output {
    run_with(
        dir,
        &format!("{}:/usr/bin:/bin", dir.join("bin").display()),
        args,
    )
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).trim_end().to_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).trim_end().to_owned()
}

fn list(dir: &Path) -> String {
    let o = run(dir, &["list"]);
    assert_eq!(code(&o), 0, "{}", err(&o));
    out(&o).replace('\n', " ")
}

fn gh_log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("gh.log")).unwrap_or_default()
}

fn set_shared(dir: &Path, line: Option<&str>) {
    let p = dir.join("shared/millwright.env");
    let text = std::fs::read_to_string(&p).unwrap();
    let mut kept: String = text
        .lines()
        .filter(|l| !l.starts_with("MW_RESERVED="))
        .map(|l| format!("{l}\n"))
        .collect();
    if let Some(l) = line {
        kept.push_str(&format!("{l}\n"));
    }
    std::fs::write(p, kept).unwrap();
}

#[test]
fn list_expands_ranges() {
    let dir = factory();
    assert_eq!(list(&dir), "5 10 11 12");
}

#[test]
fn a_number_in_a_range_is_reserved_and_reads_no_hold() {
    let dir = factory();
    assert_eq!(code(&run(&dir, &["is", "11"])), 0);
    assert_eq!(gh_log(&dir), "");
}

#[test]
fn a_number_outside_the_list_asks_github_for_its_hold() {
    let dir = factory();
    let w = world(&[13], None);
    let seen = seam::faulty(&w, &[]);
    let site = seen.clone() as Arc<dyn Site>;
    let _hosts = Hosts::of(&[("o/local", site)]);
    seam::point(&dir.join("bin"), &_hosts);
    assert_eq!(code(&run(&dir, &["is", "13"])), 1);
    let asked = seen.asked();
    assert!(
        asked.iter().any(|c| {
            c.op == Op::Board(BoardOp::WorkItem)
                && c.item == Some(Item::Ticket(TicketKey::Number(13.try_into().unwrap())))
        }),
        "{asked:?}"
    );
}

#[test]
fn is_of_a_non_number_exits_64() {
    let dir = factory();
    for bad in ["1x", "0", "012", ""] {
        assert_eq!(code(&run(&dir, &["is", bad])), 64, "{bad:?}");
    }
}

#[test]
fn a_held_issue_is_reserved_and_says_who_held_it() {
    let dir = factory();
    let _hosts = serve(&world(&[], Some(13)), &[]);
    seam::point(&dir.join("bin"), &_hosts);
    let o = run(&dir, &["is", "13"]);
    assert_eq!(code(&o), 0);
    assert_eq!(err(&o), "millwright: held #13 by=alice wait for the design");
}

/// Whose hold counts is read from the factory's own settings. Whenever they
/// or the author's right do not say, it counts.
#[test]
fn a_hold_is_of_the_people_the_factory_takes_work_from() {
    let is = |env: Option<&str>, fault: Option<IdentityOp>| {
        let dir = factory();
        if let Some(text) = env {
            std::fs::write(dir.join("shared/instance.env"), text).unwrap();
        }
        let faults: Vec<_> = fault
            .map(|op| (Op::Identity(op), Fault::Unreachable))
            .into_iter()
            .collect();
        let _hosts = serve(&world(&[], Some(13)), &faults);
        seam::point(&dir.join("bin"), &_hosts);
        code(&run(&dir, &["is", "13"]))
    };
    let of =
        |repo: &str, who: &str| format!("TEHAS_REPO={repo}\nTEHAS_ALLOWED_LABELERS=\"{who}\"\n");
    let bob = of("o/local", "bob");
    assert_eq!(is(Some(&bob), None), 1, "alice may only read");
    assert_eq!(is(Some(&of("o/local", "bob Alice")), None), 0);
    assert_eq!(is(Some(&of("o/local", "")), None), 0, "no list");
    assert_eq!(is(Some(&of("o/other", "bob")), None), 0, "another's list");
    assert_eq!(is(None, None), 0, "no settings");
    for op in [IdentityOp::AccountByLogin, IdentityOp::Standing] {
        assert_eq!(is(Some(&bob), Some(op)), 0, "{op:?}");
    }
}

#[test]
fn another_issue_held_does_not_reserve_this_one() {
    let dir = factory();
    let _hosts = serve(&world(&[13], Some(14)), &[]);
    seam::point(&dir.join("bin"), &_hosts);
    assert_eq!(code(&run(&dir, &["is", "13"])), 1);
}

#[test]
fn a_hold_not_read_is_not_not_reserved() {
    let dir = factory();
    std::fs::write(dir.join("fail"), "").unwrap();
    let o = run(&dir, &["is", "13"]);
    assert_eq!(code(&o), 2);
    assert_eq!(
        err(&o).lines().last(),
        Some("millwright: the hold of #13 was not read")
    );
}

#[test]
fn without_industry_millwright_it_exits_78() {
    let dir = factory();
    std::fs::remove_file(dir.join("bin/industry-millwright")).unwrap();
    assert_eq!(code(&run(&dir, &["is", "13"])), 78);
}

#[test]
fn a_malformed_list_exits_78() {
    let dir = factory();
    for bad in ["5 x", "12-10", "0", "5,6", "1-20000"] {
        set_shared(&dir, Some(&format!("MW_RESERVED=\"{bad}\"")));
        assert_eq!(code(&run(&dir, &["list"])), 78, "{bad}");
    }
}

#[test]
fn without_mw_reserved_it_exits_78_before_the_verb() {
    let dir = factory();
    set_shared(&dir, None);
    let o = run(&dir, &["list"]);
    assert_eq!(code(&o), 78);
    assert_eq!(
        err(&o),
        "millwright: set MW_RESERVED in the settings (empty for none)"
    );
    assert_eq!(code(&run(&dir, &["nonsense"])), 78);
}

#[test]
fn an_empty_list_reserves_nothing() {
    let dir = factory();
    set_shared(&dir, Some("MW_RESERVED="));
    let o = run(&dir, &["list"]);
    assert_eq!((code(&o), out(&o)), (0, String::new()));
}

#[test]
fn add_writes_the_local_file_once_each() {
    let dir = factory();
    set_shared(&dir, Some("MW_RESERVED="));
    let shared = std::fs::read_to_string(dir.join("shared/millwright.env")).unwrap();
    let o = run(&dir, &["add", "20", "21"]);
    assert_eq!((code(&o), out(&o)), (0, "reserved: 20 21".to_owned()));
    assert_eq!(list(&dir), "20 21");
    let o = run(&dir, &["add", "20"]);
    assert_eq!(out(&o), "reserved: 20 21");
    assert_eq!(
        std::fs::read_to_string(dir.join("shared/millwright.env")).unwrap(),
        shared
    );
    let local = std::fs::read_to_string(dir.join("local.env")).unwrap();
    assert_eq!(local.matches("MW_RESERVED=").count(), 1, "{local}");
    assert!(local.starts_with("MW_INDUSTRY=i1\n"), "{local}");
}

#[test]
fn add_keeps_the_loaded_list_and_its_ranges() {
    let dir = factory();
    let o = run(&dir, &["add", "11", "30"]);
    assert_eq!(out(&o), "reserved: 5 10-12 30");
}

#[test]
fn add_of_a_non_number_exits_64_and_writes_nothing() {
    let dir = factory();
    let before = std::fs::read_to_string(dir.join("local.env")).unwrap();
    assert_eq!(code(&run(&dir, &["add", "20", "2x"])), 64);
    assert_eq!(code(&run(&dir, &["add"])), 64);
    assert_eq!(
        std::fs::read_to_string(dir.join("local.env")).unwrap(),
        before
    );
}

#[test]
fn why_names_where_a_reservation_comes_from() {
    let dir = factory();
    let shared = dir.join("shared/millwright.env");
    let w = world(&[5, 7], Some(13));
    let _up = serve(&w, &[]);
    seam::point(&dir.join("bin"), &_up);
    let o = run(&dir, &["why", "5"]);
    assert_eq!(out(&o), format!("shared {}", shared.display()));
    assert_eq!(out(&run(&dir, &["why", "7"])), "none");
    assert_eq!(
        out(&run(&dir, &["why", "13"])),
        "held #13 by=alice wait for the design"
    );
    // A GitHub whose read of the hold fails stops `why` too.
    let _down = serve(&w, &[(Op::Board(BoardOp::WorkItem), Fault::Unreachable)]);
    seam::point(&dir.join("bin"), &_down);
    let o = run(&dir, &["why", "7"]);
    assert_eq!(code(&o), 2);
    assert!(
        err(&o).contains("the hold of #7 was not read"),
        "the faulted hold read names itself, the line only the fault can give: {}",
        err(&o)
    );
}

#[test]
fn after_an_add_the_local_list_is_the_one_loaded() {
    let dir = factory();
    let local = dir.join("local.env");
    let _hosts = serve(&world(&[5, 30], None), &[]);
    seam::point(&dir.join("bin"), &_hosts);
    run(&dir, &["add", "30"]);
    assert_eq!(
        out(&run(&dir, &["why", "30"])),
        format!("local {}", local.display())
    );
    assert_eq!(
        out(&run(&dir, &["why", "5"])),
        format!("local {}", local.display())
    );
}

#[test]
fn drop_takes_the_issue_off_the_local_list() {
    let dir = factory();
    run(&dir, &["add", "30"]);
    let o = run(&dir, &["drop", "30"]);
    assert_eq!((code(&o), out(&o)), (0, "reserved: 5 10-12".to_owned()));
    assert_eq!(list(&dir), "5 10 11 12");
    let shared = std::fs::read_to_string(dir.join("shared/millwright.env")).unwrap();
    assert!(shared.contains("MW_RESERVED=\"5 10-12\"\n"), "{shared}");
}

#[test]
fn drop_refuses_a_number_a_range_covers_or_none_does() {
    let dir = factory();
    let before = std::fs::read_to_string(dir.join("local.env")).unwrap();
    assert_eq!(code(&run(&dir, &["drop", "11"])), 64);
    assert_eq!(list(&dir), "5 10 11 12");
    assert_eq!(code(&run(&dir, &["drop", "7"])), 1);
    assert_eq!(code(&run(&dir, &["drop", "7x"])), 64);
    assert_eq!(
        std::fs::read_to_string(dir.join("local.env")).unwrap(),
        before
    );
}

#[test]
fn a_bad_verb_or_count_exits_64() {
    let dir = factory();
    for args in [
        &[][..],
        &["nope"][..],
        &["list", "1"][..],
        &["is"][..],
        &["is", "1", "2"][..],
        &["drop", "1", "2"][..],
        &["why"][..],
    ] {
        assert_eq!(code(&run(&dir, args)), 64, "{args:?}");
    }
}

// The rules beneath the verbs.

fn loaded(words: &str) -> ReservedSettings {
    settings(|k| match k {
        "MW_RESERVED" => Some(words.to_owned()),
        "MW_FACTORY" => Some("f1".to_owned()),
        "HOME" => Some("/home/t".to_owned()),
        _ => None,
    })
    .unwrap()
}

#[test]
fn the_local_file_is_found_as_mw_env_finds_it() {
    let s = loaded("");
    assert_eq!(
        s.local.as_deref(),
        Some(Path::new("/home/t/.config/millwright/f1.env"))
    );
    let s = settings(|k| match k {
        "MW_RESERVED" => Some(String::new()),
        "MW_FACTORY" => Some("f1".into()),
        "MW_CONFIG_DIR" => Some("/etc/mw".into()),
        _ => None,
    })
    .unwrap();
    assert_eq!(s.local.as_deref(), Some(Path::new("/etc/mw/f1.env")));
    let s = settings(|k| match k {
        "MW_RESERVED" => Some(String::new()),
        "MW_FACTORY_FILE" => Some("/x/a.env".into()),
        "MW_FACTORY" => Some("f1".into()),
        _ => None,
    })
    .unwrap();
    assert_eq!(s.local.as_deref(), Some(Path::new("/x/a.env")));
}

#[test]
fn unset_or_malformed_is_refused() {
    assert!(settings(|_| None).is_err());
    assert!(settings(|k| (k == "MW_RESERVED").then(|| "x".to_owned())).is_err());
}

#[test]
fn added_and_dropped() {
    let s = loaded("5 10-12");
    assert_eq!(added(&s, &[12, 30, 30]), ["5", "10-12", "30"]);
    assert_eq!(reserved_dropped(&s, 5), Ok(vec!["10-12".to_owned()]));
    assert_eq!(reserved_dropped(&s, 11), Err(NotDropped::InRange));
    assert_eq!(reserved_dropped(&s, 7), Err(NotDropped::NotListed));
    let s = loaded("5 5-6");
    assert_eq!(reserved_dropped(&s, 5), Err(NotDropped::InRange));
    assert_eq!(s.list, BTreeSet::from([5, 6]));
}

#[test]
fn rewritten_keeps_every_other_line() {
    let text = "A=1\nMW_RESERVED=\"1\"\nB=2\nMW_RESERVED=2\n";
    assert_eq!(
        rewritten(text, &["3".into(), "4-5".into()]),
        "A=1\nB=2\nMW_RESERVED=\"3 4-5\"\n"
    );
}
