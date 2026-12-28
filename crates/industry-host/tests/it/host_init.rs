//! `industry init` as a whole, and its health check, against a fake host.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Asked, Host, Script, Tehas, code_hosts, gateway};
use industry_host::Never;
use industry_host::creds::{self, elevate, elevate_annex, elevate_workshop};
use industry_host::init::{Outcome, Stop, run, take_away_left_behind, units_only};
use industry_host::{check_run, doctor};
use provision::layout::Layout;
use provision::layout::save;
use provision::{
    Call, HostName, MachineName, Op, Presence, Reach, Refusal, Target, Times, refuses, times_out,
};

use testing::copy_tree as copy;

fn root() -> testing::TestDir {
    testing::TestDir::new("industry-init-all")
}

const SECRETS: &str = "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_MODEL_TOKEN_MAIN=b\nINDUSTRY_MODEL_TOKEN_BACKUP=c\n\
INDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123\n";

/// [`SECRETS`] with the gateway key of millwright and the workshop, as `init`
/// makes it where the settings have one of them.
fn with_own_key() -> String {
    format!("{SECRETS}INDUSTRY_GATEWAY_KEY_MILLWRIGHT=value-of-millwright-0123456789abcd\n")
}

use crate::host_settings::{answers, with_servers};

/// A host that is already right: Incus, the user, the bridge, the secrets,
/// the settings checkout, units running.
pub fn ready() -> (testing::TestDir, Layout, Host) {
    let r = root();
    let l = Layout::under(&r);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &l.settings(),
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&l.settings(), settings::adapter_cert_set);
    with_servers(&l.settings());
    let h = Host::default();
    h.answer("uname -r", 0, "6.18.0-1-amd64\n");
    h.answer("systemctl --version", 0, "systemd 257 (257.9)\n");
    h.answer("ip -j -4 addr", 0, "[]");
    h.answer("ip -j -4 route", 0, "[]");
    h.answer("sh -c snap list lxd", 1, "");
    h.answer("systemctl is-active --quiet docker", 1, "");
    h.answer("firewall-cmd --state", 1, "");
    h.answer("systemd-creds decrypt", 0, SECRETS);
    (r, l, h)
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

/// What another user than root reads of a first init is open to it under a
/// strict umask too: the answers, the rows file and the folder of both.
#[test]
fn a_first_init_under_a_strict_umask_leaves_its_files_readable() {
    use std::os::unix::fs::PermissionsExt;
    if !testing::under_umask(
        "077",
        "host_init::a_first_init_under_a_strict_umask_leaves_its_files_readable",
    ) {
        return;
    }
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    let mode = |at: &Path| std::fs::metadata(at).unwrap().permissions().mode() & 0o777;
    let rows = provision::rows_file(&l);
    assert_eq!(mode(&l.answers()), 0o644, "init's answers");
    assert_eq!(mode(l.answers().parent().unwrap()), 0o755, "their folder");
    assert_eq!(
        mode(rows.parent().unwrap()),
        0o755,
        "the folder of the rows"
    );
    assert_eq!(mode(&rows), 0o644, "the rows file");
}

#[test]
fn init_twice_changes_nothing() {
    let (_r, l, h) = ready();
    let out = run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done);
    let first = h.calls.borrow().len();
    assert!(
        h.ran("systemctl daemon-reload"),
        "the first run wrote the units"
    );
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done, "the saved answers are used");
    let calls = h.calls.borrow();
    assert!(
        !calls.iter().any(|c| c == "systemctl daemon-reload"),
        "{calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("systemctl enable")),
        "{calls:#?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("systemctl restart")),
        "{calls:#?}"
    );
    assert!(!calls.iter().any(|c| c.starts_with("systemd-creds encrypt")));
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("useradd") || c.starts_with("apt-get"))
    );
    assert!(calls.len() <= first);
    drop(calls);
}

/// An `init` on a host with names waits for the run that has the workshop's
/// container, says for which, and has it itself while it writes the names.
#[test]
fn init_writes_the_names_in_its_turn() {
    use service_containers::workshop::{Stop, alone};
    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    let mut create = Some(alone(&l, "workshop create").unwrap());
    let mut said = Vec::new();
    let done = run(&h, &l, None, Some(a), &mut Never, &mut |line: &str| {
        if line.starts_with("waiting for the run at work on the workshop's container") {
            assert!(
                line.contains("industry workshop create, process "),
                "{line}"
            );
            assert!(
                !l.root.join("etc/caddy/Caddyfile").exists(),
                "written before"
            );
            create = None;
        }
        let has_it = match alone(&l, "secrets unset") {
            Err(Stop::Failed(why)) => why.contains(": industry init, process "),
            _ => false,
        };
        said.push((line.to_owned(), has_it));
    });
    assert_eq!(done.unwrap(), Outcome::Done);
    assert!(create.is_none(), "it did not wait: {said:#?}");
    let caddys = said.iter().filter(|(line, _)| line.contains("Caddy"));
    assert!(caddys.clone().count() > 0, "{said:#?}");
    assert!(caddys.clone().all(|(_, has_it)| *has_it), "{said:#?}");
    assert!(alone(&l, "secrets unset").is_ok(), "it keeps it");
}

/// An `init` that never gets its turn gives up after 30 minutes and not before,
/// says that it did not start the units and what to type, and started none.
#[test]
fn init_waits_30_minutes_for_its_turn() {
    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    let _create = service_containers::workshop::alone(&l, "workshop create").unwrap();
    let init = || run(&h, &l, None, Some(a), &mut Never, &mut quiet());
    let (done, waited) = files::paused(init);
    let Err(Stop::Failed(why)) = done else {
        panic!("{done:?}");
    };
    assert_eq!(waited, Duration::from_secs(30 * 60), "{why}");
    assert!(
        why.starts_with("waited 30 minutes: another run is at work"),
        "{why}"
    );
    let ends = "This init did not start the host's units: sudo industry init, run again, does";
    assert!(why.ends_with(ends), "{why}");
    assert_eq!(h.count("systemctl enable"), 0, "{:#?}", h.calls.borrow());
    assert!(!l.root.join("etc/caddy/Caddyfile").exists());
}

/// What an upgrade runs while it holds its locks asks for none of them: the
/// units of the release it puts in place, and the check.
#[test]
fn what_an_upgrade_runs_asks_for_no_lock_of_its() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    let run = l.names_lock();
    std::fs::create_dir_all(run.parent().unwrap()).unwrap();
    let take = |name: &str| files::Lock::new().take(&run.with_file_name(name)).unwrap();
    let _held = ["industry-upgrade.lock", "industry-upgrade-folder.lock"].map(take);
    let _container = service_containers::workshop::alone(&l, "upgrade").unwrap();
    units_only(&h, &l, None, &mut quiet()).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    doctor(&h, &l, &s, &mut quiet()).unwrap();
}

/// The first that an upgrade from a release without the read interface runs of
/// this one: each factory of the settings gets its record, which says that it is
/// read as before. Without it every factory would stand still once the programs
/// go by the records.
#[test]
fn units_only_gives_each_factory_its_first_record() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    assert!(!s.factories.is_empty());
    // As a host of that release has it.
    let records = l.read_records();
    let _ = std::fs::remove_dir_all(records.parent().unwrap());
    let _ = std::fs::remove_file(l.read_known());
    let mut said = Vec::new();
    units_only(&h, &l, None, &mut |x: &str| said.push(x.to_owned())).unwrap();
    for name in s.factories.keys() {
        let text = std::fs::read_to_string(records.join(name).join("record.json"));
        assert!(text.unwrap().contains(r#""road": "mcp""#), "{name}");
        assert_eq!(
            service_containers::read_is_left_over(&l, name),
            Ok(false),
            "{name}: {said:#?}"
        );
    }
    let known: String = s.factories.keys().map(|n| format!("{n}\n")).collect();
    assert_eq!(std::fs::read_to_string(l.read_known()).unwrap(), known);
}

/// A host with names and no [workshop]: what an upgrade and each pull run
/// writes Caddy's names again where its log has more of a call than it is to
/// have, starts Caddy once for it, and again only where that start failed. It
/// asks for no lock of an upgrade's. The doctor says of such a log what writes
/// the file.
#[test]
fn units_only_writes_caddys_log_where_there_is_no_workshop() {
    const RESTART: &str = "systemctl restart caddy";
    const LEFT_OUT: &str = "request>headers delete";
    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    run(&h, &l, None, Some(a.clone()), &mut Never, &mut quiet()).unwrap();
    let at = l.root.join("etc/caddy/Caddyfile");
    let whole = std::fs::read_to_string(&at).unwrap();
    let from = whole.find("    log {\n").expect("the log");
    let to = from + whole[from..].find("\n    }\n").unwrap() + "\n    }\n".len();
    let older = format!("{}{}", &whole[..from], &whole[to..]);
    let s = settings::load(&l.settings()).unwrap();
    assert!(s.workshop.is_none() && !older.contains(LEFT_OUT));
    let of_the_log = || {
        let mut said = Vec::new();
        doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
        said.retain(|x| x.contains("has a log that does not leave out"));
        said
    };
    let restarts = || {
        let calls = h.calls.borrow();
        calls.iter().filter(|c| c.starts_with(RESTART)).count()
    };
    let locks = l.names_lock();
    let take = |name: &str| {
        files::Lock::new()
            .take(&locks.with_file_name(name))
            .unwrap()
    };
    let _held = ["industry-upgrade.lock", "industry-upgrade-folder.lock"].map(take);
    let units = || units_only(&h, &l, None, &mut quiet());
    assert_eq!(of_the_log(), [""; 0]);

    // As a release leaves it that has no record of Caddy's start.
    std::fs::write(&at, &older).unwrap();
    std::fs::remove_file(l.caddy_started()).unwrap();
    let said = of_the_log();
    assert!(
        said.len() == 1 && said[0].ends_with("This puts it right: sudo industry init"),
        "{said:?}"
    );
    h.calls.borrow_mut().clear();
    units().unwrap();
    assert_eq!(std::fs::read_to_string(&at).unwrap(), whole, "the names");
    assert_eq!(restarts(), 1);
    assert_eq!(of_the_log(), [""; 0]);
    units().unwrap();
    assert_eq!(restarts(), 1, "the next one starts nothing");

    // Caddy did not start: the run says so, and the next one starts it.
    std::fs::write(&at, &older).unwrap();
    h.answer(RESTART, 1, "");
    let why = units().unwrap_err();
    assert!(matches!(&why, Stop::Failed(e) if e.contains("journalctl -u caddy")));
    h.answer(RESTART, 0, "");
    units().unwrap();
    assert_eq!(restarts(), 3);
    units().unwrap();
    assert_eq!(restarts(), 3);

    // A file that is not industry's, and a host without names, stay.
    let own = format!("# by hand\n{older}");
    std::fs::write(&at, &own).unwrap();
    units().unwrap();
    assert_eq!(std::fs::read_to_string(&at).unwrap(), own);
    std::fs::write(&at, &older).unwrap();
    save(&l, &answers()).unwrap();
    units().unwrap();
    assert_eq!(std::fs::read_to_string(&at).unwrap(), older);
    assert_eq!(restarts(), 3);
}

/// The Caddyfile as v2.2.3 wrote it, on a host with names, a gateway people
/// call and no [workshop]: what an upgrade runs writes the file of this
/// release, whose gateway's site ends a call when its caller leaves.
#[test]
fn units_only_writes_the_gateways_site_anew_over_the_file_of_2_2_3() {
    const FLUSH: &str = "        flush_interval -1\n";
    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    run(&h, &l, None, Some(a), &mut Never, &mut quiet()).unwrap();
    let person = "[[developer]]\nname = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n";
    add(&l, "industry.toml", person);
    let at = l.root.join("etc/caddy/Caddyfile");
    let units = || {
        std::fs::remove_file(l.caddy_started()).unwrap();
        units_only(&h, &l, None, &mut quiet()).unwrap();
    };
    units();
    let whole = std::fs::read_to_string(&at).unwrap();
    let from = whole.find("    log {\n").expect("the log");
    let to = from + whole[from..].find("\n    }\n").unwrap() + "\n    }\n".len();
    let site = whole.find("\nhttp://gateway.").expect("the gateway's site");
    let opens = "reverse_proxy ";
    let line = site + whole[site..].find(opens).unwrap();
    let line = line + whole[line..].find('\n').unwrap() + 1;
    let older = format!(
        "{}{}{FLUSH}{}",
        &whole[..from],
        &whole[to..line],
        &whole[line..]
    );
    assert!(!whole.contains("flush_interval"), "{whole}");
    std::fs::write(&at, &older).unwrap();
    units();
    assert_eq!(std::fs::read_to_string(&at).unwrap(), whole);
}

/// With a [workshop] its `create` writes the names, which gives the word too.
#[test]
fn units_only_leaves_the_names_to_the_workshops_create() {
    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    save(&l, &a).unwrap();
    let toml = "[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
        model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    add(&l, "industry.toml", toml);
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), env).unwrap();
    let at = l.root.join("etc/caddy/Caddyfile");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let older = "# Written by industry init: names\n{\n    admin off\n}\n";
    std::fs::write(&at, older).unwrap();
    let _create = service_containers::workshop::alone(&l, "upgrade").unwrap();
    units_only(&h, &l, None, &mut quiet()).unwrap();
    assert_eq!(std::fs::read_to_string(&at).unwrap(), older);
    assert_eq!(h.count("systemctl restart caddy"), 0);
}

/// A second factory in the settings, as a merge brings it: init makes its
/// gateway key in the shared layer.
fn merge_factory(l: &Layout) {
    let from = l.settings().join("factories/acme-web");
    let to = l.settings().join("factories/acme-site");
    std::fs::create_dir_all(&to).unwrap();
    for f in ["factory.toml", "instance.env"] {
        let text = std::fs::read_to_string(from.join(f)).unwrap();
        std::fs::write(
            to.join(f),
            text.replace("example-org/acme-web", "example-org/acme-site"),
        )
        .unwrap();
    }
}

const GATEWAY_RESTART: &str = "systemctl try-restart industry-gateway.service";
const LOOP_RESTART: &str = "systemctl try-restart industry-loop.service";

#[test]
fn a_new_gateway_key_restarts_the_units_of_the_shared_layer_and_only_them() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    merge_factory(&l);
    h.calls.borrow_mut().clear();

    let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done);
    assert_eq!(h.count(GATEWAY_RESTART), 1);
    assert_eq!(h.count(LOOP_RESTART), 1, "the loop reads the layer too");
    assert_eq!(
        h.count("systemctl try-restart"),
        2,
        "{:#?}",
        h.calls.borrow()
    );
}

#[test]
fn no_new_key_no_restart() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    h.calls.borrow_mut().clear();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count("systemctl try-restart"), 0);
}

/// The settings of `l` with a workshop whose chat reads the example's factory,
/// and `h` with every secret that asks for: the layer's text.
fn with_a_chat(l: &Layout, h: &Host) -> String {
    crate::host_settings::with_workshop(l);
    let layer = format!(
        "{}INDUSTRY_GITHUB_CLIENT_ID=id-1\nINDUSTRY_GITHUB_CLIENT_SECRET=secret-1\n\
         INDUSTRY_MCP_KEY_ACME_WEB=0123456789abcdef0123456789abcdef89ab\n",
        with_own_key()
    );
    h.answer("systemd-creds decrypt", 0, &layer);
    layer
}

/// `layer` without the MCP key of the factory, which the gateway does not read.
fn without_mcp_key(layer: &str) -> String {
    let kept = layer
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("INDUSTRY_MCP_KEY_"));
    kept.collect()
}

#[test]
fn a_secret_the_gateway_does_not_read_restarts_only_the_loop() {
    let (_r, l, h) = ready();
    let had = with_a_chat(&l, &h);
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    // The chat's key for the factory is not there: init makes it.
    h.answer("systemd-creds decrypt", 0, &without_mcp_key(&had));
    h.calls.borrow_mut().clear();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert!(h.ran("systemd-creds encrypt"), "the key was written");
    assert_eq!(h.count(GATEWAY_RESTART), 0);
    assert_eq!(h.count(LOOP_RESTART), 1, "any change restarts the loop");
    assert_eq!(h.count("systemctl try-restart"), 1);

    h.answer("systemd-creds decrypt", 0, &had);
    h.calls.borrow_mut().clear();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count("systemctl try-restart"), 0, "once is enough");
}

#[test]
fn a_key_written_while_waiting_restarts_the_gateway_when_init_finishes() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    merge_factory(&l);
    // A pool's token is missing: a restart now would stop a gateway that runs.
    h.answer(
        "systemd-creds decrypt",
        0,
        &SECRETS.replace("INDUSTRY_MODEL_TOKEN_MAIN=b\n", ""),
    );
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert!(matches!(out, Outcome::Waiting(_)), "{out:?}");
    assert!(h.ran("systemd-creds encrypt"));
    assert_eq!(h.count(GATEWAY_RESTART), 0);

    // The next run writes nothing new: the key is already there.
    let keys =
        format!("{SECRETS}INDUSTRY_GATEWAY_KEY_ACME_SITE=0123456789abcdef0123456789abcdef9999\n");
    h.answer("systemd-creds decrypt", 0, &keys);
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(out, Outcome::Done);
    assert!(!h.ran("systemd-creds encrypt"));
    assert_eq!(h.count(GATEWAY_RESTART), 1);

    h.calls.borrow_mut().clear();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count(GATEWAY_RESTART), 0, "once is enough");
}

/// A host that init is done with, and nothing recorded since.
fn settled() -> (testing::TestDir, Layout, Host) {
    let (r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    h.calls.borrow_mut().clear();
    (r, l, h)
}

/// The names in industry's folder that begin as the three marks do, in order.
fn marks(l: &Layout) -> Vec<String> {
    let names = std::fs::read_dir(l.gateway_stale().parent().unwrap()).unwrap();
    let mut names: Vec<String> = names
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| {
            ["gateway-stale", "loop-stale", "units-stale"]
                .iter()
                .any(|mark| n.starts_with(mark))
        })
        .collect();
    names.sort();
    names
}

fn no_marks() -> Vec<String> {
    Vec::new()
}

/// The name an init gives the mark `mark` while it restarts the units.
fn aside(mark: &Path) -> PathBuf {
    let id = settings::secrets::random_id().unwrap();
    PathBuf::from(format!("{}.taken-{id}", mark.display()))
}

/// How often the gateway and the loop were restarted since the last look.
pub fn restarts(h: &Host) -> (usize, usize) {
    let of = (h.count(GATEWAY_RESTART), h.count(LOOP_RESTART));
    h.calls.borrow_mut().clear();
    of
}

/// An init that finds the mark `mark`, while another run makes it again as
/// `unit` is restarted: that one stays, and the next init restarts the units
/// `again` times, the gateway's and the loop's.
fn a_mark_made_meanwhile_stays(mark: fn(&Layout) -> PathBuf, unit: &str, again: (usize, usize)) {
    let (_r, l, h) = settled();
    let mark = mark(&l);
    std::fs::write(&mark, "").unwrap();
    let mut made = 0;
    run(&h, &l, None, None, &mut Never, &mut |line: &str| {
        if line.starts_with(&format!("restart {unit} ")) {
            std::fs::write(&mark, "").unwrap();
            made += 1;
        }
    })
    .unwrap();
    assert_eq!(made, 1, "the restart was not met");
    assert_eq!(restarts(&h), again);
    let name = mark.file_name().unwrap().to_str().unwrap();
    assert_eq!(marks(&l), [name], "the mark made during the restart");
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(restarts(&h), again, "the next init restarts for it");
    assert_eq!(marks(&l), no_marks());
}

#[test]
fn a_gateway_mark_made_during_the_restart_is_for_the_next_init() {
    a_mark_made_meanwhile_stays(Layout::gateway_stale, "industry-gateway.service", (1, 1));
}

#[test]
fn a_loop_mark_made_during_the_restart_is_for_the_next_init() {
    a_mark_made_meanwhile_stays(Layout::loop_stale, "industry-loop.service", (0, 1));
}

#[test]
fn a_restart_that_fails_keeps_the_marks_for_the_next_init() {
    for (marked, failing, again) in [
        (
            Layout::gateway_stale as fn(&Layout) -> PathBuf,
            GATEWAY_RESTART,
            (1, 1),
        ),
        (Layout::loop_stale, LOOP_RESTART, (0, 1)),
    ] {
        let (_r, l, h) = settled();
        std::fs::write(marked(&l), "").unwrap();
        h.answer(failing, 1, "");
        match run(&h, &l, None, None, &mut Never, &mut quiet()) {
            Err(Stop::Failed(why)) => assert!(why.starts_with("restart industry-"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            marks(&l).len(),
            1,
            "after {failing} failed: {:?}",
            marks(&l)
        );
        h.answer(failing, 0, "");
        restarts(&h);
        run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert_eq!(restarts(&h), again, "the init after {failing} failed");
        assert_eq!(marks(&l), no_marks());
    }
}

const RELOAD: &str = "systemctl daemon-reload";

/// The loop's unit as another release wrote it.
fn an_older_unit(l: &Layout) -> (PathBuf, String) {
    let at = l.units().join("industry-loop.service");
    let now = std::fs::read_to_string(&at).unwrap();
    std::fs::write(&at, format!("{now}# of another release\n")).unwrap();
    (at, now)
}

/// Wherever an init that changed a unit ends before its restarts, the next one
/// has systemd read the units and starts the services again, and the one after
/// it does neither.
#[test]
fn an_init_that_ends_early_leaves_the_restarts_for_its_units_to_the_next() {
    type Set = fn(&Host, &Layout, bool);
    let places: [(&str, Set); 6] = [
        ("systemd does not read the units", |h, _, ends| {
            h.answer(RELOAD, i32::from(ends), "");
        }),
        ("it waits for the deploy key", |h, l, ends| {
            let there = format!("test -d {}/.git", l.settings().display());
            h.answer(&there, i32::from(ends), "");
            h.answer_containing("ls-remote", i32::from(ends), "");
        }),
        ("it waits for a secret", |h, _, ends| {
            h.answer("systemd-creds decrypt", 0, if ends { "" } else { SECRETS });
        }),
        ("the names are not written", |h, l, ends| {
            if ends {
                std::fs::remove_file(l.caddy_started()).unwrap();
            }
            h.answer("systemctl restart caddy", i32::from(ends), "");
        }),
        ("a service does not start", |h, _, ends| {
            h.answer(LOOP_RESTART, i32::from(ends), "");
        }),
        ("the settings do not load", |_, l, ends| {
            let (at, away) = (
                l.settings().join("industry.toml"),
                l.settings().join("away"),
            );
            let (from, to) = if ends { (at, away) } else { (away, at) };
            std::fs::rename(from, to).unwrap();
        }),
    ];
    for (place, set) in places {
        let (_r, l, h) = ready();
        let mut a = answers();
        a.names = Some("tehas".to_owned());
        run(&h, &l, None, Some(a), &mut Never, &mut quiet()).unwrap();
        assert_eq!(marks(&l), no_marks(), "{place}: before");
        let (at, now) = an_older_unit(&l);
        set(&h, &l, true);
        restarts(&h);
        let done = run(&h, &l, None, None, &mut Never, &mut quiet());
        assert!(!matches!(done, Ok(Outcome::Done)), "{place}: {done:?}");
        assert_eq!(std::fs::read_to_string(&at).unwrap(), now, "{place}");
        let left = marks(&l);
        let of_units = left.iter().filter(|mark| mark.starts_with("units-stale"));
        assert_eq!(of_units.count(), 1, "{place}: {left:?}");

        set(&h, &l, false);
        restarts(&h);
        let done = run(&h, &l, None, None, &mut Never, &mut quiet());
        assert_eq!(done.unwrap(), Outcome::Done, "{place}");
        // A mark that an init took aside is of units that systemd has read.
        let read = place == "a service does not start" || h.ran(RELOAD);
        assert!(read, "{place}: systemd did not read the units again");
        assert_eq!(restarts(&h), (1, 1), "{place}: the next init");
        assert_eq!(marks(&l), no_marks(), "{place}");

        run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert!(!h.ran(RELOAD), "{place}: once is enough");
        assert_eq!(restarts(&h), (0, 0), "{place}: once is enough");
    }
}

/// The mark is there before a unit is: where it cannot be made, an init
/// changes no unit, and the next one finds the change still to do. `init
/// --units-only`, which every upgrade runs, says so and goes on.
#[test]
fn an_init_changes_no_unit_without_its_mark() {
    let (_r, l, h) = settled();
    let (at, now) = an_older_unit(&l);
    std::fs::create_dir(l.units_stale()).unwrap();
    let why = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap_err();
    let why = format!("{why:?}");
    assert!(why.contains("units-stale: Is a directory"), "{why}");
    assert_ne!(std::fs::read_to_string(&at).unwrap(), now);
    let mut said = Vec::new();
    units_only(&h, &l, None, &mut |x: &str| said.push(x.to_owned())).unwrap();
    let of_it = |x: &String| x.contains("units-stale: Is a directory");
    assert!(said.iter().any(of_it), "{said:?}");
    assert_eq!(std::fs::read_to_string(&at).unwrap(), now);
}

/// The unit that lets the bridge through beside Docker has the mark too.
#[test]
fn an_init_that_ends_early_leaves_a_mark_for_the_unit_of_a_fix() {
    let (_r, l, h) = settled();
    h.answer("systemctl is-active --quiet docker", 0, "");
    h.answer("systemctl is-enabled --quiet industry-forward", 1, "");
    h.answer(RELOAD, 1, "");
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap_err();
    assert!(l.units().join("industry-forward.service").exists());
    assert_eq!(marks(&l), ["units-stale"]);
}

/// A pull that has only an adapter host to tell, while an init changes a unit
/// and ends early: the init's mark is the init's, and the next one restarts.
#[test]
fn a_pull_leaves_the_mark_of_an_init_that_ends_beside_it() {
    let (_r, l, h) = settled();
    std::fs::write(industry_host::adapter::hosts_stale(&l), "").unwrap();
    let mut met = false;
    units_only(&h, &l, None, &mut |line: &str| {
        if met || !line.contains("read the units") {
            return;
        }
        met = true;
        an_older_unit(&l);
        h.answer("systemd-creds decrypt", 0, "");
        let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert!(matches!(out, Outcome::Waiting(_)), "{out:?}");
        h.answer("systemd-creds decrypt", 0, SECRETS);
    })
    .unwrap();
    assert!(met, "no init beside the pull");
    assert!(marks(&l).contains(&"units-stale".to_owned()), "taken away");
    restarts(&h);
    let done = run(&h, &l, None, None, &mut Never, &mut quiet());
    assert_eq!(done.unwrap(), Outcome::Done);
    assert_eq!(restarts(&h), (1, 1));
}

/// A mark that stood as a pull began, and that an init restarted the services
/// for meanwhile, does not come back with the end of the pull.
#[test]
fn a_pull_does_not_bring_back_a_mark_that_an_init_was_through_with() {
    let (_r, l, h) = settled();
    std::fs::write(l.units_stale(), "an init's\n").unwrap();
    let mut met = false;
    units_only(&h, &l, None, &mut |line: &str| {
        if met || !line.contains("read the units") {
            return;
        }
        met = true;
        let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert_eq!(out, Outcome::Done);
        assert_eq!(marks(&l), no_marks());
    })
    .unwrap();
    assert!(met, "no init beside the pull");
    assert_eq!(marks(&l), no_marks());
}

/// Upgrades to a release and back to one, on a host that init is done with
/// and with a unit that changes. A whole one restarts the services itself and
/// leaves nothing to the next init, also where its check fails, where the
/// release knows no mark and where none can be made. One that is cut before
/// its restarts leaves them to the next init.
#[test]
fn an_upgrade_leaves_its_restarts_to_the_next_init_only_where_it_is_cut() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum End {
        Whole,
        NoMark,
        FailedCheck,
        Cut,
    }
    for (tag, knows, end) in [
        ("v9.0.0", true, End::Cut),
        ("v9.0.0", true, End::Whole),
        ("v9.0.0", true, End::NoMark),
        ("v9.0.0", true, End::FailedCheck),
        ("v1.0.0", false, End::Whole),
        ("v1.0.0", false, End::Cut),
    ] {
        let case = format!("{tag}, {end:?}");
        let (_r, l, h) = settled();
        crate::host_upgrade::work_of_roots(&l);
        crate::host_upgrade::release_package_bytes(
            &h,
            tag,
            &crate::host_upgrade::release_package(tag),
        );
        h.answer("uname -m", 0, "x86_64\n");
        let (at, now) = an_older_unit(&l);
        if end == End::NoMark {
            std::fs::create_dir(l.units_stale()).unwrap();
        }
        if end == End::FailedCheck {
            h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
        }
        // The release's own program, on a host of the same folders.
        let (_other, _, its) = ready();
        let on = l.clone();
        h.does("industry init --units-only", move || {
            if knows {
                units_only(&its, &on, None, &mut quiet()).unwrap();
            } else {
                std::fs::write(&at, now).unwrap();
            }
        });
        let mut said = Vec::new();
        let mut say = |line: &str| {
            said.push(line.to_owned());
            assert!(
                end != End::Cut || !line.starts_with("restart industry-gateway"),
                "killed"
            );
        };
        let upgrade = std::panic::AssertUnwindSafe(|| {
            let signed = crate::host_upgrade::signed;
            industry_host::upgrade::run(&h, &l, "1.2.3", Some(tag), true, signed, &mut say)
        });
        let done = std::panic::catch_unwind(upgrade);
        let whole = matches!(done, Ok(Ok(())));
        assert_eq!(done.is_err(), end == End::Cut, "{case}");
        assert_eq!(
            whole,
            matches!(end, End::Whole | End::NoMark),
            "{case}: {said:#?}"
        );
        if end == End::NoMark {
            let of_it = |x: &String| x.contains("units-stale: Is a directory");
            assert!(said.iter().any(of_it), "{case}: {said:#?}");
            continue;
        }
        let left = usize::from(end == End::Cut);
        assert_eq!(marks(&l).len(), left, "{case}: {:?}", marks(&l));
        h.answer("systemctl is-active --quiet industry-loop.service", 0, "");
        restarts(&h);
        run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert_eq!(restarts(&h), (left, left), "{case}: the next init");
        assert_eq!(marks(&l), no_marks(), "{case}");
    }
}

/// An init that changes a unit while an upgrade restarts its services, and
/// ends early, leaves a mark that the upgrade does not take away: the next init
/// restarts the services for it.
#[test]
fn an_upgrade_leaves_the_mark_of_an_init_that_ends_beside_its_restarts() {
    let (_r, l, h) = settled();
    let tag = "v9.0.0";
    crate::host_upgrade::work_of_roots(&l);
    let package = crate::host_upgrade::release_package(tag);
    crate::host_upgrade::release_package_bytes(&h, tag, &package);
    h.answer("uname -m", 0, "x86_64\n");
    let mut inits = None;
    let mut say = |line: &str| {
        if inits.is_some() || !line.starts_with("restart industry-gateway") {
            return;
        }
        an_older_unit(&l);
        h.answer("systemd-creds decrypt", 0, "");
        let out = run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert!(matches!(out, Outcome::Waiting(_)), "{out:?}");
        h.answer("systemd-creds decrypt", 0, SECRETS);
        inits = Some(std::fs::read_to_string(l.units_stale()).unwrap());
    };
    let signed = crate::host_upgrade::signed;
    industry_host::upgrade::run(&h, &l, "1.2.3", Some(tag), true, signed, &mut say).unwrap();
    assert!(inits.is_some(), "no init beside the restarts");
    let stands = std::fs::read_to_string(l.units_stale()).ok();
    assert_eq!(stands, inits, "the init's mark");
    restarts(&h);
    let done = run(&h, &l, None, None, &mut Never, &mut quiet());
    assert_eq!(done.unwrap(), Outcome::Done);
    assert_eq!(restarts(&h), (1, 1));
    assert_eq!(marks(&l), no_marks());
}

/// `init --units-only`, which a pull and an upgrade run, restarts nothing and
/// leaves no mark of its own. Where it ends before systemd has read the units
/// the next one has them read, once, and the mark stays for the next init, as
/// one of an init does.
#[test]
fn units_only_has_the_units_read_that_an_earlier_run_changed() {
    let (_r, l, h) = settled();
    an_older_unit(&l);
    units_only(&h, &l, None, &mut quiet()).unwrap();
    assert_eq!(h.count(RELOAD), 1);
    assert_eq!(marks(&l), no_marks(), "its own");

    an_older_unit(&l);
    h.answer(RELOAD, 1, "");
    units_only(&h, &l, None, &mut quiet()).unwrap_err();
    h.answer(RELOAD, 0, "");
    for reads in [1, 0] {
        assert_eq!(restarts(&h), (0, 0));
        units_only(&h, &l, None, &mut quiet()).unwrap();
        assert_eq!(h.count(RELOAD), reads);
        assert_eq!(marks(&l), ["units-stale"]);
    }
    // One that changes a unit beside it does not take it for its own.
    an_older_unit(&l);
    restarts(&h);
    units_only(&h, &l, None, &mut quiet()).unwrap();
    assert_eq!(h.count(RELOAD), 1);
    assert_eq!(marks(&l), ["units-stale"]);
    restarts(&h);
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(restarts(&h), (1, 1));
    assert_eq!(marks(&l), no_marks());
}

/// A changed unit of an adapter host restarts it in the next run too, where the
/// run that changed it did not come to that.
#[test]
fn an_adapter_host_is_restarted_for_a_unit_that_an_earlier_run_changed() {
    let (_r, l, h) = new_host("v9.9.9");
    run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
    let units = std::fs::read_dir(l.units()).unwrap();
    let mut units = units.map(|e| e.unwrap().path());
    let unit = units
        .find(|p| {
            let name = p.file_name().unwrap().to_str().unwrap();
            name.starts_with("industry-adapter@") && name.ends_with(".service")
        })
        .expect("a host's unit");
    let now = std::fs::read_to_string(&unit).unwrap();
    std::fs::write(&unit, format!("{now}# of another release\n")).unwrap();
    h.answer(RELOAD, 1, "");
    run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap_err();
    assert_eq!(std::fs::read_to_string(&unit).unwrap(), now);
    h.answer(RELOAD, 0, "");
    let restart = "systemctl try-restart industry-adapter@";
    for again in [true, false] {
        h.calls.borrow_mut().clear();
        run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
        assert_eq!(h.count(restart) > 0, again);
    }
}

#[test]
fn a_mark_that_a_killed_init_took_restarts_the_units() {
    for (marked, again) in [
        (Layout::units_stale as fn(&Layout) -> PathBuf, (1, 1)),
        (Layout::gateway_stale, (1, 1)),
        (Layout::loop_stale, (0, 1)),
    ] {
        let (_r, l, h) = settled();
        let left = aside(&marked(&l));
        std::fs::write(&left, "").unwrap();
        run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert_eq!(restarts(&h), again, "{} was left", left.display());
        assert_eq!(marks(&l), no_marks());
    }
}

/// One init restarts for both marks and leaves nothing of them; with no mark
/// nothing is restarted. A file that only begins as a taken mark is a person's.
#[test]
fn an_init_leaves_nothing_of_the_marks_and_without_one_restarts_nothing() {
    let (_r, l, h) = settled();
    std::fs::write(l.gateway_stale(), "").unwrap();
    std::fs::write(l.loop_stale(), "").unwrap();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(restarts(&h), (1, 1));
    assert_eq!(marks(&l), no_marks(), "what one init leaves");

    let own = "gateway-stale.taken-by-hand";
    std::fs::write(l.gateway_stale().with_file_name(own), "").unwrap();
    run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(restarts(&h), (0, 0), "no mark, no restart");
    assert_eq!(marks(&l), [own], "a person's file");
}

/// A second init takes a mark of its own while the first restarts the units.
/// Where its restart fails, the first does not remove what it took. Where it
/// gets to its end, it restarted the units after both marks and removes both,
/// which is no fault to the first.
#[test]
fn an_init_removes_no_mark_that_another_took_after_it() {
    for fails in [true, false] {
        let (_r, l, h) = settled();
        std::fs::write(l.gateway_stale(), "").unwrap();
        let mut first = no_marks();
        let mut both = no_marks();
        let done = run(&h, &l, None, None, &mut Never, &mut |line: &str| {
            if !line.starts_with("restart industry-gateway.service ") {
                return;
            }
            first = marks(&l);
            std::fs::write(l.gateway_stale(), "").unwrap();
            h.answer(GATEWAY_RESTART, i32::from(fails), "");
            let second = run(&h, &l, None, None, &mut Never, &mut quiet());
            h.answer(GATEWAY_RESTART, 0, "");
            assert_eq!(second.is_err(), fails, "{second:?}");
            both = marks(&l);
        });
        assert_eq!(done.unwrap(), Outcome::Done);
        assert_eq!(first.len(), 1, "{first:?}");
        if !fails {
            assert_eq!(both, no_marks(), "the second restarted after both");
            assert_eq!(marks(&l), no_marks());
            continue;
        }
        assert_eq!(both.len(), 2, "{both:?}");
        both.retain(|name| *name != first[0]);
        assert_eq!(marks(&l), both, "what the second init took");
        restarts(&h);
        run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert_eq!(restarts(&h), (1, 1), "the next init restarts for it");
        assert_eq!(marks(&l), no_marks());
    }
}

/// Another init takes the marks of this one and removes them before the layer
/// is written: this one has them again at its own end, and restarts the units
/// that read what it changed.
#[test]
fn marks_taken_before_the_secrets_are_written_are_made_again() {
    for gateways in [true, false] {
        let (_r, l, h) = ready();
        let had = with_a_chat(&l, &h);
        run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
        if gateways {
            merge_factory(&l);
        } else {
            h.answer("systemd-creds decrypt", 0, &without_mcp_key(&had));
        }
        restarts(&h);
        let made = if gateways {
            vec![l.gateway_stale(), l.loop_stale()]
        } else {
            vec![l.loop_stale()]
        };
        h.does("systemd-creds encrypt", move || {
            for mark in &made {
                std::fs::remove_file(mark).expect("a mark from before the write");
            }
        });
        run(&h, &l, None, None, &mut Never, &mut quiet()).unwrap();
        assert!(h.ran("systemd-creds encrypt"), "nothing was written");
        let want = (usize::from(gateways), 1);
        assert_eq!(restarts(&h), want, "a key of the gateway's: {gateways}");
        assert_eq!(marks(&l), no_marks());
    }
}

/// The marks go once the units are restarted, before the check: on a host whose
/// check fails, each init after that restarts nothing.
#[test]
fn a_check_that_fails_leaves_no_mark() {
    let (_r, l, h) = settled();
    std::fs::write(l.gateway_stale(), "").unwrap();
    std::fs::write(l.loop_stale(), "").unwrap();
    h.port().reachable(&[gateway()]);
    for want in [(1, 1), (0, 0)] {
        match run(&h, &l, None, None, &mut Never, &mut quiet()) {
            Err(Stop::Failed(why)) => assert!(why.contains("cannot reach"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(marks(&l), no_marks(), "after the check failed");
        assert_eq!(restarts(&h), want);
    }
}

/// The secrets are written and said to be, and the run stops on the mark that
/// cannot be made after them.
#[test]
fn a_mark_that_cannot_be_made_after_the_write_stops_the_init() {
    let (_r, l, h) = settled();
    merge_factory(&l);
    let mark = l.loop_stale();
    h.does("systemd-creds encrypt", move || {
        std::fs::remove_file(&mark).unwrap();
        std::fs::create_dir(&mark).unwrap();
    });
    let mut said = Vec::new();
    let done = run(&h, &l, None, None, &mut Never, &mut |line: &str| {
        said.push(line.to_owned());
    });
    let why = format!("{:?}", done.expect_err("the mark was not made"));
    let mark = l.loop_stale().display().to_string();
    assert!(why.contains(&format!("{mark}: Is a directory")), "{why}");
    assert!(
        said.contains(&"the secrets: written".to_owned()),
        "{said:?}"
    );
    assert_eq!(restarts(&h), (0, 0));
}

#[test]
fn preflight_problem_stops_before_any_step() {
    let (_r, l, h) = ready();
    h.answer("uname -r", 0, "6.8.0-31-generic\n");
    h.answer("sh -c snap list lxd", 0, "lxd 5.21\n");
    match run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()) {
        Err(Stop::Settings(e)) => {
            assert!(
                e.contains("6.12") && e.contains("LXD"),
                "every problem: {e}"
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(!h.ran("useradd") && !h.ran("apt-get"));
    assert!(h.port().never(|c| matches!(c, Call::InitStorage)));
    assert!(!l.units().exists(), "no unit written");
}

#[test]
fn waiting_does_not_start_units() {
    let (_r, l, h) = ready();
    h.answer("systemd-creds decrypt", 0, "");
    h.answer("systemctl is-enabled", 1, "");
    let out = run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    match out {
        Outcome::Waiting(needs) => assert_eq!(needs.secrets.len(), 3),
        other => panic!("{other:?}"),
    }
    assert!(!h.ran("systemctl enable"));
    assert!(
        l.units().join("industry-loop.service").exists(),
        "written, not started"
    );
}

#[test]
fn units_start_once_the_secrets_are_there() {
    let (_r, l, h) = ready();
    h.answer("sh -c systemctl is-enabled", 1, "");
    let mut p = Script::default();
    run(&h, &l, None, Some(answers()), &mut p, &mut quiet()).unwrap();
    for u in [
        "industry-gateway.service",
        "industry-loop.service",
        "industry-pull.timer",
        "industry-disk.timer",
    ] {
        assert!(h.ran(&format!("systemctl enable --now {u}")), "{u}");
    }
}

#[test]
fn done_prints_create_lines_for_missing_factories() {
    let next = "next: sudo industry factory create acme-web".to_owned();
    let said_of = |h: &Host, l: &Layout| {
        let mut said = Vec::new();
        run(h, l, None, Some(answers()), &mut Never, &mut |s: &str| {
            said.push(s.to_owned())
        })
        .unwrap();
        said
    };
    let (_r, l, h) = ready();
    let said = said_of(&h, &l);
    assert!(said.contains(&next), "{said:#?}");
    // A machine that is there, running or not, has nothing next; nor has
    // one whose state does not read, which answered.
    let acme = Target::Factory(MachineName::new("acme-web").unwrap());
    for p in [Presence::Running, Presence::Stopped] {
        let (_r, l, h) = ready();
        h.port().machine(&acme, p);
        assert!(!said_of(&h, &l).contains(&next), "{p:?}");
    }
    let (_r, l, h) = ready();
    h.port().machine(&acme, Presence::Running).fail(
        Op::State,
        Times::Always,
        provision::odd(Op::State, "Frozen"),
    );
    assert!(!said_of(&h, &l).contains(&next));
    // One whose presence the host cannot tell is not said to be made
    // either: only the strict read's answer says a machine is not there.
    let (_r, l, h) = ready();
    h.port()
        .machine(&acme, Presence::Running)
        .fail(Op::State, Times::Always, times_out(Op::State));
    assert!(!said_of(&h, &l).contains(&next));
}

/// The storage, in init's words at b76a24f5: done already on a host that
/// has its pool, made where it has none, and failed in front of the reason.
#[test]
fn the_storage_says_and_fails_in_init_s_words() {
    let said_of = |h: &Host, l: &Layout| {
        let mut said = Vec::new();
        let done = run(h, l, None, Some(answers()), &mut Never, &mut |s: &str| {
            said.push(s.to_owned())
        });
        (done, said)
    };
    let (_r, l, h) = ready();
    let (_, said) = said_of(&h, &l);
    assert!(
        said.contains(&"Incus storage: already done".to_owned()),
        "{said:#?}"
    );
    assert!(h.port().never(|c| matches!(c, Call::InitStorage)));
    let no_pool = || {
        let (r, l, h) = ready();
        h.incus(false, true);
        (r, l, h)
    };
    let (_r, l, h) = no_pool();
    let (_, said) = said_of(&h, &l);
    assert!(said.contains(&"Incus storage".to_owned()), "{said:#?}");
    assert!(h.port().calls().contains(&Call::InitStorage));
    // A pool the host cannot be asked about is made too.
    let (_r, l, h) = ready();
    h.port().fail(Op::Pool, Times::Always, times_out(Op::Pool));
    said_of(&h, &l).0.unwrap();
    assert!(h.port().calls().contains(&Call::InitStorage));
    let (_r, l, h) = no_pool();
    h.port()
        .fail(Op::InitStorage, Times::Always, times_out(Op::InitStorage));
    match said_of(&h, &l).0 {
        Err(Stop::Failed(e)) => assert_eq!(e, "Incus storage: incus: no answer in 25s"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn no_answers_and_no_one_to_ask_stops() {
    let (_r, l, h) = ready();
    match run(&h, &l, None, None, &mut Never, &mut quiet()) {
        Err(Stop::Settings(e)) => assert!(e.contains("settings"), "{e}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn asked_answers_are_kept() {
    let (_r, l, h) = ready();
    let mut p = Script::default();
    p.lines
        .extend(["git@github.com:acme/settings.git".into(), String::new()]);
    run(&h, &l, None, None, &mut p, &mut quiet()).unwrap();
    let kept = provision::layout::load(&l).unwrap().unwrap();
    assert_eq!(kept, answers());
}

#[test]
fn check_collects_every_failure() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl is-active --quiet industry-gateway.service",
        3,
        "",
    );
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    h.port().reachable(&[gateway()]);
    let s = settings::load(&l.settings()).unwrap();
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(e.len() >= 3, "{e:#?}");
}

/// Every origin of the shipped entry is asked, and no host beside them.
#[test]
fn check_asks_each_host_of_the_code_host_and_the_gateway_from_a_container() {
    let (_r, l, h) = ready();
    let s = settings::load(&l.settings()).unwrap();
    check_run(&h, &l, &s, &mut quiet()).unwrap();
    let calls = h.port().calls();
    let asked: Vec<&Vec<Reach>> = calls
        .iter()
        .filter_map(|c| match c {
            Call::Reach(targets) => Some(targets),
            _ => None,
        })
        .collect();
    let [targets] = asked.as_slice() else {
        panic!("one probe: {calls:?}");
    };
    let entry = provision::releases::vetted_entry().unwrap();
    let mut want: Vec<Reach> = entry
        .origins
        .iter()
        .map(|o| Reach::CodeHost(HostName::new(&o.host).unwrap()))
        .collect();
    want.push(gateway());
    assert!(want.len() > 2, "{want:?}");
    assert_eq!(**targets, want);
}

/// A probe that cannot be made is the check's failure, in the probe's own
/// words, and nothing is said of the network.
#[test]
fn check_says_why_the_probe_cannot_be_made() {
    let (_r, l, h) = ready();
    h.port()
        .fail(Op::Reach, Times::Always, refuses(Refusal::Invalid));
    let s = settings::load(&l.settings()).unwrap();
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e, ["refused"], "{e:#?}");
}

/// The host a credential rides to and the one git clones from fail the check
/// by name. The others serve files, and a firewall may close one: each is
/// said, and the check passes.
#[test]
fn check_names_each_host_of_the_code_host_that_is_out_of_reach() {
    let (needed, files) = code_hosts();
    let (_r, l, h) = ready();
    h.port()
        .reachable(&[files.clone(), vec![gateway()]].concat());
    let s = settings::load(&l.settings()).unwrap();
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        [
            "a container on the bridge cannot reach api.github.com",
            "a container on the bridge cannot reach github.com"
        ]
    );
    let (_r, l, h) = ready();
    h.port()
        .reachable(&[needed.clone(), files[1..].to_vec(), vec![gateway()]].concat());
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |t: &str| said.push(t.to_owned())).unwrap();
    let of_hosts: Vec<&String> = said.iter().filter(|t| t.contains("cannot reach")).collect();
    assert_eq!(
        of_hosts,
        [
            "a container on the bridge cannot reach release-assets.githubusercontent.com: \
          the factories download no file from it"
        ]
    );
    let (_r, l, h) = ready();
    h.port().reachable(&[needed, files].concat());
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        vec!["a container on the bridge cannot reach the gateway at 192.0.2.1:8480".to_owned()],
    );
}

/// The example's settings with `[millwright]` over acme-web, and its unit
/// written for `factories`.
fn with_millwright(l: &Layout, factories: &[&str]) -> settings::Settings {
    let mut s = settings::load(&l.settings()).unwrap();
    let decides = settings::Decides {
        repo: "acme/web".to_owned(),
        allowed: Vec::new(),
    };
    s.millwright = Some(settings::Millwright {
        model: "small-model".to_owned(),
        pool: "main".to_owned(),
        tickets: PathBuf::from("tickets"),
        factories: [("acme-web".to_owned(), decides)].into(),
    });
    let written: Vec<String> = factories.iter().map(|f| (*f).to_owned()).collect();
    industry_host::write_units(l, &l.settings(), Some(&written), &mut || Ok(())).unwrap();
    s
}

#[test]
fn check_passes_a_millwright_unit_that_matches_the_settings() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "success\n",
    );
    let s = with_millwright(&l, &["acme-web"]);
    check_run(&h, &l, &s, &mut quiet()).unwrap();
}

#[test]
fn check_reports_a_millwright_unit_without_a_factory_layer_line() {
    // The lines stay for this release (the previous release's check wants
    // them), so the check wants them too and never calls them stale.
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "success\n",
    );
    let s = with_millwright(&l, &["acme-web"]);
    let path = l.units().join("industry-millwright.service");
    let have = std::fs::read_to_string(&path).unwrap();
    assert!(
        have.contains("LoadCredentialEncrypted=acme-web.env\n"),
        "{have}"
    );
    std::fs::write(
        &path,
        have.replace("LoadCredentialEncrypted=acme-web.env\n", ""),
    )
    .unwrap();
    let e = check_run(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(
        e.iter()
            .any(|x| x.contains("lacks LoadCredentialEncrypted=acme-web.env")),
        "{e:#?}"
    );
}

#[test]
fn check_fails_when_millwrights_last_run_failed_under_an_active_timer() {
    let (_r, l, h) = ready();
    h.answer("systemd-creds decrypt", 0, &with_own_key());
    h.answer(
        "systemctl is-active --quiet industry-millwright.timer",
        0,
        "",
    );
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "exit-code\n",
    );
    let s = with_millwright(&l, &["acme-web"]);
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.len(), 1, "{e:#?}");
    assert!(e[0].contains("last run failed: exit-code"), "{e:#?}");
}

#[test]
fn the_check_init_and_upgrade_end_with_says_millwrights_failed_last_run() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "exit-code\n",
    );
    let s = with_millwright(&l, &["acme-web"]);
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert!(
        said.iter()
            .any(|x| x.contains("last run failed: exit-code")),
        "{said:#?}"
    );
}

#[test]
fn doctor_fails_when_millwrights_last_result_cannot_be_read() {
    let (_r, l, h) = ready();
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        1,
        "",
    );
    let s = with_millwright(&l, &["acme-web"]);
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert!(
        e.iter().any(|x| x.contains("cannot read the last result")),
        "{e:#?}"
    );
    check_run(&h, &l, &s, &mut quiet()).unwrap();
}

/// How the doctor asks for a factory's archive.
const ARCHIVE_UNITS: &str = "systemctl show --timestamp=unix";
const TIMER_ON: &str =
    "LoadState=loaded\nActiveState=active\nUnitFileState=enabled\nResult=success\n";
const TIMER_OFF: &str =
    "LoadState=loaded\nActiveState=inactive\nUnitFileState=disabled\nResult=success\n";
const NEVER_RAN: &str = "LoadState=loaded\nActiveState=inactive\nUnitFileState=static\n\
    Result=success\nExecMainStatus=0\nExecMainExitTimestamp=\n";
const RAN_WELL: &str = "LoadState=loaded\nActiveState=inactive\nUnitFileState=static\n\
    Result=success\nExecMainStatus=0\nExecMainExitTimestamp=@1700000100\n";
const RUN_FAILED: &str = "LoadState=loaded\nActiveState=failed\nUnitFileState=static\n\
    Result=exit-code\nExecMainStatus=1\nExecMainExitTimestamp=@1700000100\n";

/// The time so many hours ago.
fn ago(hours: u64) -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_secs() - hours * 60 * 60
}

/// A timer that is on since `up` hours and last started a run `ran` hours ago.
/// The next one comes at a time of its own.
fn timer(up: u64, ran: Option<u64>) -> String {
    let ran = ran.map(|h| format!("@{}", ago(h))).unwrap_or_default();
    format!(
        "{TIMER_ON}ActiveEnterTimestamp=@{}\nLastTriggerUSec={ran}\n\
         NextElapseUSecRealtime=@4000000000\n",
        ago(up)
    )
}

/// The host's settings with an archive in `dir`.
fn with_archive(l: &Layout, dir: &Path) -> settings::Settings {
    let text = format!("[archive]\ndir = {:?}\n", dir.display().to_string());
    add(l, "industry.toml", &text);
    settings::load(&l.settings()).unwrap()
}

/// What the doctor finds and says of factory acme-web's archive, where
/// systemd answers `units` and the last good run kept `kept`.
fn of_the_archive(
    units: Option<[&str; 2]>,
    kept: Option<provision::ArchiveState>,
) -> (Vec<String>, Vec<String>) {
    of_the_archive_on(&ready(), units, kept)
}

/// [`of_the_archive`] on a host that was made ready.
fn of_the_archive_on(
    (r, l, h): &(testing::TestDir, Layout, Host),
    units: Option<[&str; 2]>,
    kept: Option<provision::ArchiveState>,
) -> (Vec<String>, Vec<String>) {
    let (code, text) = units.map_or((1, String::new()), |two| (0, two.join("\n")));
    h.answer(ARCHIVE_UNITS, code, &text);
    let dir = r.join("archive");
    let s = with_archive(l, &dir);
    if let Some(kept) = kept {
        std::fs::create_dir(&dir).unwrap();
        provision::write_state(&dir, "acme-web", &kept).unwrap();
    }
    let mut said = Vec::new();
    let found = doctor(h, l, &s, &mut |t: &str| said.push(t.to_owned()));
    let shows = h
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("systemctl"))
        .cloned()
        .collect::<Vec<_>>();
    assert!(
        shows.iter().all(|c| ["show", "is-active", "list-units"]
            .iter()
            .any(|verb| c.starts_with(&format!("systemctl {verb}")))),
        "doctor starts nothing: {shows:#?}"
    );
    let of = |all: Vec<String>| -> Vec<String> {
        all.into_iter()
            .filter(|t| t.starts_with("factory acme-web: "))
            .collect()
    };
    (of(found.err().unwrap_or_default()), of(said))
}

fn good_at(at: u64) -> Option<provision::ArchiveState> {
    Some(provision::ArchiveState {
        archived: Some(at),
        ..Default::default()
    })
}

/// What a run that failed since keeps of itself: when the first one began.
fn tried_at(at: u64) -> Option<provision::ArchiveState> {
    Some(provision::ArchiveState {
        tried: Some(at),
        ..Default::default()
    })
}

/// A failed archive fails the doctor, with when the last good one was as far
/// as that is on record: by the run itself, or by an earlier release's fetch
/// of the analytics.
#[test]
fn the_doctor_names_a_factory_whose_last_archive_failed() {
    let tail = "journalctl -u industry-archive@acme-web.service says why. With that put right, \
        sudo systemctl start industry-archive@acme-web.service archives it at once";
    let fetched = provision::ArchiveState {
        fetched: Some(1_700_000_000),
        ..Default::default()
    };
    for (kept, since) in [
        (
            good_at(1_700_000_000),
            "none was good since 2023-11-14T22:13:20Z",
        ),
        (Some(fetched), "none was good since 2023-11-14T22:13:20Z"),
        (None, "no good one is on record"),
    ] {
        let (failed, said) = of_the_archive(Some([TIMER_ON, RUN_FAILED]), kept);
        assert_eq!(
            failed,
            [format!(
                "factory acme-web: its last archive failed (exit 1), and {since}: {tail}"
            )]
        );
        assert_eq!(said, Vec::<String>::new());
    }
    for how in ["signal", "timeout"] {
        let run = RUN_FAILED.replace("exit-code", how);
        let (failed, _) = of_the_archive(Some([TIMER_ON, &run]), None);
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(failed[0].contains(&format!("failed ({how})")), "{failed:?}");
    }
}

/// Nothing is said of an archive that is well: one whose last run was good, one
/// that runs now, and one that a run by hand after the failure put right.
#[test]
fn the_doctor_is_silent_on_an_archive_that_is_well() {
    let runs = RUN_FAILED.replace("ActiveState=failed", "ActiveState=activating");
    let none = (Vec::<String>::new(), Vec::<String>::new());
    for (run, kept) in [
        (NEVER_RAN, good_at(ago(47))),
        (RAN_WELL, good_at(ago(47))),
        (&runs, good_at(ago(47))),
        (RUN_FAILED, good_at(ago(1))),
    ] {
        let on = timer(20, None);
        assert_eq!(of_the_archive(Some([&on, run]), kept), none, "{run}");
    }
}

/// The check `init` and `upgrade` end with asks nothing of the archives, with
/// `[archive]` or without.
#[test]
fn only_the_doctor_asks_for_the_archives() {
    let (r, l, h) = ready();
    h.answer(ARCHIVE_UNITS, 0, &[TIMER_ON, RUN_FAILED].join("\n"));
    let mut said = Vec::new();
    let s = settings::load(&l.settings()).unwrap();
    assert!(s.archive.is_none());
    check_run(&h, &l, &s, &mut |t: &str| said.push(t.to_owned())).unwrap();
    let s = with_archive(&l, &r.join("archive"));
    check_run(&h, &l, &s, &mut |t: &str| said.push(t.to_owned())).unwrap();
    assert!(!h.ran(ARCHIVE_UNITS), "{:#?}", h.calls.borrow());
    assert!(!h.ran("systemctl list-units"), "{:#?}", h.calls.borrow());
    assert!(!said.iter().any(|t| t.contains("archive")), "{said:#?}");
}

/// Without `[archive]` a timer that is on fails the doctor in one line, since
/// each run of it fails. One that is off or not there is nothing to say, and an
/// answer that does not read is said.
#[test]
fn the_doctor_names_the_timers_that_are_on_without_an_archive() {
    let missing = "LoadState=not-found\nActiveState=inactive\nUnitFileState=\nResult=success\n";
    for (timer, fails, says) in [
        (TIMER_ON, true, false),
        (&TIMER_OFF.replace("disabled", "enabled"), true, false),
        (&TIMER_ON.replace("=enabled", "=disabled"), true, false),
        (TIMER_OFF, false, false),
        (missing, false, false),
        ("", false, true),
    ] {
        let (_root, l, h) = ready();
        h.answer(ARCHIVE_UNITS, 0, &[timer, RUN_FAILED].join("\n"));
        let s = settings::load(&l.settings()).unwrap();
        let mut said = Vec::new();
        let e = doctor(&h, &l, &s, &mut |t: &str| said.push(t.to_owned()));
        let of = |lines: Vec<String>| -> Vec<String> {
            let about = |t: &String| t.contains("industry-archive@");
            lines.into_iter().filter(about).collect()
        };
        let (e, said) = (of(e.err().unwrap_or_default()), of(said));
        assert_eq!(
            (e.len(), said.len()),
            (fails.into(), says.into()),
            "{timer}{e:#?}{said:#?}"
        );
        let line = "industry.toml has no [archive], so no factory of this host is archived";
        assert!(e.iter().all(|t| t.starts_with(line)), "{e:#?}");
        let off = "sudo systemctl disable --now industry-archive@acme-web.timer";
        assert!(e.iter().all(|t| t.ends_with(off)), "{e:#?}");
    }
}

/// A timer that is missing, or enabled and not running, fails the doctor. One
/// that nobody enabled is said, and a failure of a run by hand is then no
/// failure each day.
#[test]
fn the_doctor_says_a_timer_that_is_off() {
    let missing = "LoadState=not-found\nActiveState=inactive\nUnitFileState=\nResult=success\n";
    let stopped = TIMER_OFF.replace("disabled", "enabled");
    let not_enabled = TIMER_ON.replace("=enabled", "=disabled");
    for (timer, fails, words) in [
        (
            missing,
            true,
            "sudo industry init --units-only, then sudo systemctl enable --now",
        ),
        (&stopped, true, "enabled and does not run"),
        (
            TIMER_OFF,
            false,
            "[archive] is set and industry-archive@acme-web.timer is off",
        ),
        (&not_enabled, false, "runs and is not enabled"),
    ] {
        let run = if timer.contains("ActiveState=active") {
            RAN_WELL
        } else {
            RUN_FAILED
        };
        let (failed, said) = of_the_archive(Some([timer, run]), good_at(ago(1)));
        let (some, none) = if fails {
            (failed, said)
        } else {
            (said, failed)
        };
        assert_eq!((some.len(), none.len()), (1, 0), "{some:?} {none:?}");
        assert!(some[0].contains(words), "{some:?}");
        assert!(
            some[0].contains("industry-archive@acme-web.timer"),
            "{some:?}"
        );
    }
}

/// What a good run left undone is said and fails nothing, a machine's control
/// characters left out.
#[test]
fn the_doctor_says_what_a_good_archive_left_undone() {
    let kept = provision::ArchiveState {
        archived: Some(ago(1)),
        left: vec!["the archive lacks the factory's first cycle\u{1b}[2J".to_owned()],
        ..Default::default()
    };
    let (failed, said) = of_the_archive(Some([TIMER_ON, RAN_WELL]), Some(kept));
    assert_eq!(failed, Vec::<String>::new());
    assert_eq!(
        said,
        [
            "factory acme-web: its last archive did not fail, and said: \
          the archive lacks the factory's first cycle [2J"
        ]
    );
}

/// The age of the last good archive counts by itself: systemd says success of a
/// run that failed once the host has started again or a person reset it. The
/// hours are those the timer is on, since its last start of a run, and since the
/// last good one.
#[test]
fn the_doctor_counts_the_age_of_the_last_good_archive() {
    let runs = RAN_WELL.replace("ActiveState=inactive", "ActiveState=activating");
    let since = "no good archive since 20";
    let next = "as after the host was off, and brings the next one at 2096-10-02T07:06:40Z";
    // What the case is, the timer, the run, the last good one, and what is said
    // of it and whether as a failure.
    type Case<'a> = (
        &'a str,
        String,
        &'a str,
        Option<u64>,
        Option<(bool, [&'a str; 2])>,
    );
    let cases: [Case<'_>; 9] = [
        (
            "started again",
            timer(1, Some(12)),
            NEVER_RAN,
            Some(72),
            Some((true, [since, "journalctl -u"])),
        ),
        (
            "reset",
            timer(200, Some(12)),
            RAN_WELL,
            Some(72),
            Some((true, [since, "archives it at once"])),
        ),
        (
            "starts no run",
            timer(100, Some(74)),
            RAN_WELL,
            Some(74),
            Some((true, [since, ""])),
        ),
        (
            "two days",
            timer(200, Some(12)),
            RAN_WELL,
            Some(49),
            Some((true, [since, ""])),
        ),
        (
            "not two days",
            timer(200, Some(12)),
            RAN_WELL,
            Some(47),
            None,
        ),
        (
            "off for a week",
            timer(4, Some(170)),
            NEVER_RAN,
            Some(170),
            Some((false, [since, next])),
        ),
        (
            "not caught up",
            timer(6, Some(170)),
            NEVER_RAN,
            Some(170),
            Some((true, [since, ""])),
        ),
        (
            "by hand only, and switched on today",
            timer(20, None),
            NEVER_RAN,
            Some(170),
            Some((false, [since, next])),
        ),
        (
            "runs now",
            timer(1, Some(0)),
            &runs,
            Some(170),
            Some((false, [since, "One runs now"])),
        ),
    ];
    for (case, on, run, good, says) in cases {
        let kept = good.and_then(|h| good_at(ago(h)));
        let (failed, said) = of_the_archive(Some([&on, run]), kept);
        let Some((fails, words)) = says else {
            assert!(
                failed.is_empty() && said.is_empty(),
                "{case}: {failed:?} {said:?}"
            );
            continue;
        };
        let (some, none) = if fails {
            (failed, said)
        } else {
            (said, failed)
        };
        assert_eq!(
            (some.len(), none.len()),
            (1, 0),
            "{case}: {some:?} {none:?}"
        );
        assert!(
            words.iter().all(|w| some[0].contains(w)),
            "{case}: {some:?}"
        );
    }
}

/// An archive that was never good counts from its first try, which stays on
/// record when the host starts again, when the timer is off for a month, and when
/// industry is updated, however new its program is. A record without one, as an
/// earlier release leaves it, fails nothing. None of these is silent.
#[test]
fn an_archive_that_was_never_good_counts_from_its_first_try() {
    let first = "the first try was at 20";
    let next = "brings the next one at 2096-10-02T07:06:40Z";
    let runs = RAN_WELL.replace("ActiveState=inactive", "ActiveState=activating");
    let by_an_earlier = || provision::ArchiveState {
        fetched: Some(ago(500)),
        ..Default::default()
    };
    let both = provision::ArchiveState {
        tried: Some(ago(72)),
        ..by_an_earlier()
    };
    let on = timer(200, Some(12));
    let cases = [
        (
            "late",
            &on,
            RAN_WELL,
            tried_at(ago(49)),
            true,
            [first, "says why"],
        ),
        (
            "not late",
            &on,
            RAN_WELL,
            tried_at(ago(47)),
            false,
            [first, next],
        ),
        (
            "started again",
            &timer(1, Some(12)),
            NEVER_RAN,
            tried_at(ago(72)),
            true,
            [first, ""],
        ),
        (
            "off for a month and on again",
            &timer(4, Some(700)),
            NEVER_RAN,
            tried_at(ago(700)),
            false,
            [first, next],
        ),
        (
            "failed for a week, off for a month and on again",
            &timer(4, Some(730)),
            NEVER_RAN,
            tried_at(ago(900)),
            true,
            [first, ""],
        ),
        (
            "a month and a run",
            &timer(4, Some(2)),
            RAN_WELL,
            tried_at(ago(700)),
            true,
            [first, ""],
        ),
        (
            "runs now",
            &on,
            &runs,
            tried_at(ago(72)),
            false,
            [first, "One runs now"],
        ),
        (
            "fetched before, tried since",
            &on,
            RAN_WELL,
            Some(both),
            true,
            ["no good archive since 20", ""],
        ),
        (
            "updated today",
            &on,
            RAN_WELL,
            Some(by_an_earlier()),
            false,
            ["last started one at 20", next],
        ),
        (
            "no record",
            &on,
            RAN_WELL,
            None,
            false,
            ["no archive is on record yet", next],
        ),
        (
            "never ran",
            &timer(100, None),
            NEVER_RAN,
            None,
            false,
            ["its timer brings the next one at", ""],
        ),
        (
            "no times",
            &TIMER_ON.to_owned(),
            RAN_WELL,
            None,
            false,
            ["within 29 hours", ""],
        ),
    ];
    for (case, on, run, kept, fails, words) in cases {
        let host = ready();
        std::fs::create_dir_all(host.1.bin()).unwrap();
        std::fs::write(host.1.bin().join("industry"), "new today").unwrap();
        let (failed, said) = of_the_archive_on(&host, Some([on, run]), kept);
        let (some, none) = if fails {
            (failed, said)
        } else {
            (said, failed)
        };
        assert_eq!(
            (some.len(), none.len()),
            (1, 0),
            "{case}: {some:?} {none:?}"
        );
        assert!(
            words.iter().all(|w| some[0].contains(w)),
            "{case}: {some:?}"
        );
    }
    let (failed, said) = of_the_archive(Some([TIMER_OFF, RAN_WELL]), tried_at(ago(700)));
    assert_eq!((failed.len(), said.len()), (0, 1), "{failed:?} {said:?}");
    assert!(said[0].contains("is off"), "{said:?}");
}

/// A time on record that is still to come, or is no date, hides no failure and
/// is said.
#[test]
fn the_doctor_believes_no_archive_of_a_time_to_come() {
    for (at, words) in [
        (ago(0) + 3 * 60 * 60, "which is still to come"),
        (u64::MAX, "which is no date"),
    ] {
        let on = timer(200, Some(12));
        for (run, kept, fails) in [
            (RUN_FAILED, good_at(at), 1),
            (RAN_WELL, good_at(at), 0),
            (RUN_FAILED, tried_at(at), 1),
            (RAN_WELL, tried_at(at), 0),
        ] {
            let (failed, said) = of_the_archive(Some([&on, run]), kept);
            assert_eq!(
                (failed.len(), said.len()),
                (fails, 1),
                "{failed:?} {said:?}"
            );
            assert!(
                said[0].contains("cannot be true") && said[0].contains(words),
                "{said:?}"
            );
            assert!(
                failed
                    .iter()
                    .all(|t| t.contains("no good one is on record")),
                "{failed:?}"
            );
        }
    }
}

/// `systemctl enable` fails on a masked timer, so the way out begins with the
/// mask. A masked service lets its timer run and does nothing.
#[test]
fn the_doctor_says_how_a_mask_comes_off() {
    let (t, s) = (
        "industry-archive@acme-web.timer",
        "industry-archive@acme-web.service",
    );
    for (state, unmask) in [("masked", "unmask"), ("masked-runtime", "unmask --runtime")] {
        let timer = format!(
            "LoadState=masked\nActiveState=failed\nUnitFileState={state}\nResult=resources\n"
        );
        let (failed, said) = of_the_archive(Some([&timer, NEVER_RAN]), good_at(ago(1)));
        assert_eq!((failed.len(), said.len()), (0, 1), "{failed:?} {said:?}");
        let way = format!("sudo systemctl {unmask} {t}, then sudo systemctl enable --now {t}");
        assert!(said[0].ends_with(&way), "{said:?}");
    }
    let masked = NEVER_RAN.replace("loaded", "masked");
    let (failed, _) = of_the_archive(Some([&timer(20, None), &masked]), good_at(ago(1)));
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(
        failed[0].ends_with(&format!("sudo systemctl unmask {s}")),
        "{failed:?}"
    );
}

/// A timer that is on for a project the settings do not have is named, whether
/// it runs or only starts with the host, and with `[archive]` or without. One
/// that failed or is masked is not on.
#[test]
fn the_doctor_names_a_timer_of_no_factory() {
    for archive in [true, false] {
        let (r, l, h) = ready();
        h.answer(ARCHIVE_UNITS, 0, &[TIMER_OFF, NEVER_RAN].join("\n"));
        h.answer(
            "systemctl list-units --all",
            0,
            "industry-archive@acme-web.timer loaded active waiting of acme-web\n\
             industry-archive@gone-api.timer loaded active waiting of gone-api\n\
             \u{25cf} industry-archive@bad.timer loaded failed failed of bad\n",
        );
        let wants = l.units().join("timers.target.wants");
        std::fs::create_dir_all(&wants).unwrap();
        for name in ["old", "masked", "acme-web"] {
            let link = format!("industry-archive@{name}.timer");
            std::os::unix::fs::symlink("../industry-archive@.timer", wants.join(link)).unwrap();
        }
        let mask = l.units().join("industry-archive@masked.timer");
        std::os::unix::fs::symlink("/dev/null", mask).unwrap();
        let s = match archive {
            true => with_archive(&l, &r.join("archive")),
            false => settings::load(&l.settings()).unwrap(),
        };
        let mut e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
        e.retain(|t| t.contains("have no factory"));
        let line = |name: &str| {
            let timer = format!("industry-archive@{name}.timer");
            format!(
                "{timer} is on, and the settings have no factory {name}, so each of its runs \
                 fails: sudo systemctl disable --now {timer}"
            )
        };
        assert_eq!(e, [line("gone-api"), line("old")], "{archive}");
    }
}

/// The kept state is another user's file: a link in its place is not followed,
/// and the doctor says that it does not know.
#[test]
fn the_doctor_follows_no_link_in_the_archive() {
    let (r, l, h) = ready();
    h.answer(ARCHIVE_UNITS, 0, &[TIMER_ON, RAN_WELL].join("\n"));
    let dir = r.join("archive");
    std::fs::create_dir(&dir).unwrap();
    let kept = good_at(1_700_000_000).unwrap();
    provision::write_state(&dir, "acme-web", &kept).unwrap();
    let at = provision::state_path(&dir, "acme-web");
    let other = r.join("other");
    std::fs::rename(&at, &other).unwrap();
    std::os::unix::fs::symlink(&other, &at).unwrap();
    let s = with_archive(&l, &dir);
    let mut said = Vec::new();
    let _ = doctor(&h, &l, &s, &mut |t: &str| said.push(t.to_owned()));
    let told = |t: &String| t.contains("is not known") && t.contains("no plain file");
    assert!(said.iter().any(told), "{said:#?}");
}

/// An answer that is none, or is half of one, never reads as well.
#[test]
fn the_doctor_fails_on_units_it_cannot_read() {
    for units in [
        None,
        Some([TIMER_ON, ""]),
        Some(["", ""]),
        Some([TIMER_ON, "LoadState=loaded\n"]),
        Some([TIMER_ON, "LoadState=loaded\nActiveState=inactive\n"]),
    ] {
        let (failed, _) = of_the_archive(units, None);
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(
            failed[0].contains("cannot read the state of its archive"),
            "{failed:?}"
        );
    }
}

/// The line for the main server's token, which [`lacks_a_token`] leaves out.
const TOKEN_NOT_SET: &str = "INDUSTRY_MODEL_TOKEN_MAIN is not set: \
    printf '%s' \"$VALUE\" | sudo industry secrets set INDUSTRY_MODEL_TOKEN_MAIN";

/// A host like [`ready`] whose layer lacks the main server's token and holds
/// the App's key under its old spelling.
fn lacks_a_token() -> (testing::TestDir, Layout, Host) {
    let (r, l, h) = ready();
    let layer = "INDUSTRY_GITHUB_APP_KEY=value-of-the-app-key\n\
        INDUSTRY_MODEL_TOKEN_BACKUP=value-of-the-backup\n\
        INDUSTRY_GATEWAY_KEY_ACME_WEB=value-of-the-factory-0123456789ab\n";
    h.answer("systemd-creds decrypt", 0, layer);
    (r, l, h)
}

#[test]
fn the_doctor_names_a_secret_not_set_with_its_command() {
    let (_r, l, h) = lacks_a_token();
    let s = settings::load(&l.settings()).unwrap();
    let mut said = Vec::new();
    let e = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap_err();
    assert_eq!(e, [TOKEN_NOT_SET]);
    said.extend(e);
    assert!(!said.iter().any(|x| x.contains("value-of")), "{said:#?}");
}

/// A failed check puts the old release back, and a host may have run well
/// without the secret: the upgrade says it. `init` waits before its check.
#[test]
fn the_check_an_upgrade_ends_with_says_a_missing_secret_and_passes() {
    let (_r, l, h) = lacks_a_token();
    let s = settings::load(&l.settings()).unwrap();
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert!(said.iter().any(|x| x == TOKEN_NOT_SET), "{said:#?}");
}

/// The gateway refuses a caller with no usable key and serves the others, so
/// the doctor is where a person reads which factory it is, and what to do
/// (#3318). The check an upgrade ends with says it and passes.
#[test]
fn the_doctor_names_a_factory_whose_gateway_key_is_missing_or_no_key() {
    let (_r, l, h) = ready();
    let s = settings::load(&l.settings()).unwrap();
    let var = "INDUSTRY_GATEWAY_KEY_ACME_WEB";
    let without: String = SECRETS
        .lines()
        .filter(|x| !x.starts_with(var))
        .map(|x| format!("{x}\n"))
        .collect();
    for (held, why, how) in [
        (
            String::new(),
            "is not set",
            "sudo industry init, which makes one",
        ),
        (
            format!("{var}=value-of-9\n"),
            "is shorter than 32 characters",
            "sudo industry secrets unset INDUSTRY_GATEWAY_KEY_ACME_WEB and sudo industry init, which makes a new one",
        ),
        (
            format!("{var}=\n"),
            "is empty or has spaces",
            "sudo industry secrets unset INDUSTRY_GATEWAY_KEY_ACME_WEB and sudo industry init, which makes a new one",
        ),
    ] {
        h.answer("systemd-creds decrypt", 0, &format!("{without}{held}"));
        let line = format!(
            "factory acme-web: {var} {why}, so the gateway refuses its model calls: run {how}, \
             then sudo industry factory create acme-web, which gives the factory its key (when it \
             runs, sudo industry factory drain acme-web before that create, and sudo industry \
             factory undrain acme-web after it)"
        );
        let mut said = Vec::new();
        let e = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap_err();
        assert_eq!(e, [line.as_str()]);
        check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
        assert!(said.contains(&line), "{said:#?}");
        assert!(!said.iter().any(|x| x.contains("value-of")), "{said:#?}");
    }
}

/// Millwright's key is the workshop's too: the doctor names both. A person's
/// key is said and fails nothing: no factory waits for it.
#[test]
fn the_doctor_names_industrys_own_gateway_key_and_a_persons() {
    let (_r, l, h) = ready();
    let mut s = with_millwright(&l, &["acme-web"]);
    let alice = settings::Developer {
        name: "alice".to_owned(),
        project: "acme-web".to_owned(),
        pool: "main".to_owned(),
    };
    s.developers.insert("alice".to_owned(), alice);
    let short = format!("{SECRETS}INDUSTRY_GATEWAY_KEY_DEV_ALICE=value-of-8\n");
    h.answer("systemd-creds decrypt", 0, &short);
    let mut said = Vec::new();
    let e = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap_err();
    let own = "millwright and the workshop: INDUSTRY_GATEWAY_KEY_MILLWRIGHT is not set, so the \
               gateway refuses their model calls: run sudo industry init, which makes one";
    assert!(e.iter().any(|x| x == own), "{e:#?}");
    assert!(!e.iter().any(|x| x.contains("alice")), "{e:#?}");
    let hers = "developer alice: INDUSTRY_GATEWAY_KEY_DEV_ALICE is shorter than 32 characters: \
                sudo industry developer key alice";
    assert!(said.iter().any(|x| x == hers), "{said:#?}");
    said.extend(e);
    assert!(!said.iter().any(|x| x.contains("value-of")), "{said:#?}");
}

/// What the doctor says of two factories with one key, followed, leaves
/// neither with it: a machine that still holds the old key is then nobody
/// until its own create, and not the other factory (#3363).
#[test]
fn the_doctor_s_way_out_leaves_no_factory_with_the_shared_key() {
    let (_r, l, h) = ready();
    merge_factory(&l);
    let s = settings::load(&l.settings()).unwrap();
    let shared = "value-of-both-0123456789abcdef0123456789";
    let text = SECRETS.replace("0123456789abcdef0123456789abcdef0123", shared);
    let vars = ["ACME_SITE", "ACME_WEB"].map(|n| format!("INDUSTRY_GATEWAY_KEY_{n}"));
    let text = format!("{text}{}={shared}\n", vars[0]);
    h.answer("systemd-creds decrypt", 0, &text);
    let failed = doctor(&h, &l, &s, &mut |_: &str| {}).unwrap_err();
    let mut gone = Vec::new();
    for name in ["acme-site", "acme-web"] {
        let create = format!("then sudo industry factory create {name}, ");
        let line = failed.iter().find(|x| x.contains(&create)).unwrap();
        let (_, run) = line.split_once("sudo industry secrets unset ").unwrap();
        let (unset, then) = run.split_once(" and sudo industry init, ").unwrap();
        assert!(then.starts_with("once for all of them, "), "{line}");
        gone.push(unset.split(' ').collect::<Vec<_>>());
    }
    assert_eq!(gone, [vars.clone(), vars.clone()]);
    let left = text
        .lines()
        .filter(|x| !vars.iter().any(|v| x.starts_with(v)));
    let left: String = left.map(|x| format!("{x}\n")).collect();
    assert!(!left.contains(shared), "{left}");

    // What `init` makes for the ones that are gone.
    h.answer("systemd-creds decrypt", 0, &left);
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    let made = h.input_text("systemd-creds encrypt --name=industry.env");
    let made = made.unwrap();
    let new = vars.map(|v| settings::envfile::value_of(&made, &v).unwrap());
    assert!(new[0] != new[1] && !made.contains(shared), "{made}");
    h.answer("systemd-creds decrypt", 0, &made);
    let failed = doctor(&h, &l, &s, &mut |_: &str| {})
        .err()
        .unwrap_or_default();
    assert!(
        !failed.iter().any(|x| x.contains("also the key")),
        "{failed:#?}"
    );
}

/// Callers of one key are refused by the gateway, each of them, so the doctor
/// names each with the others and with what gives it a key of its own
/// (#3363). It fails where a factory or industry's own callers are among
/// them, and not for people alone. A factory with models of its own calls no
/// gateway, so what it holds is nobody's twin.
#[test]
fn the_doctor_names_callers_with_one_key() {
    let (_r, l, h) = ready();
    let mut s = with_millwright(&l, &["acme-web"]);
    for name in ["alice", "bob"] {
        let person = settings::Developer {
            name: name.to_owned(),
            project: "acme-web".to_owned(),
            pool: "main".to_owned(),
        };
        s.developers.insert(name.to_owned(), person);
    }
    let held = |keys: [&str; 4]| {
        let vars = ["ACME_WEB", "MILLWRIGHT", "DEV_ALICE", "DEV_BOB"];
        let keys = vars.iter().zip(keys).map(|(var, key)| {
            format!("INDUSTRY_GATEWAY_KEY_{var}=value-of-{key}-0123456789abcdef0123456789\n")
        });
        let rest = SECRETS.lines().filter(|x| !x.contains("GATEWAY_KEY"));
        rest.map(|x| format!("{x}\n"))
            .chain(keys)
            .collect::<String>()
    };
    let told = |s: &settings::Settings, keys: [&str; 4]| {
        h.answer("systemd-creds decrypt", 0, &held(keys));
        let mut said = Vec::new();
        let failed = doctor(&h, &l, s, &mut |x: &str| said.push(x.to_owned()));
        let twins = |lines: Vec<String>| -> Vec<String> {
            let shown = |x: &String| x.contains("value-of") || x.contains("01234");
            assert!(!lines.iter().any(shown), "{lines:#?}");
            let twin = |x: &String| x.contains("also the key of");
            lines.into_iter().filter(twin).collect()
        };
        (twins(failed.err().unwrap_or_default()), twins(said))
    };
    let (failed, said) = told(&s, ["1", "1", "2", "3"]);
    let web = "factory acme-web: INDUSTRY_GATEWAY_KEY_ACME_WEB is also the key of millwright and \
               the workshop, so the gateway refuses its model calls: run sudo industry secrets \
               unset INDUSTRY_GATEWAY_KEY_ACME_WEB INDUSTRY_GATEWAY_KEY_MILLWRIGHT and sudo \
               industry init, once for all of them, which makes new ones, then sudo industry \
               factory create acme-web, ";
    let own = "millwright and the workshop: INDUSTRY_GATEWAY_KEY_MILLWRIGHT is also the key of \
               factory acme-web, so the gateway refuses their model calls: run sudo industry \
               secrets unset INDUSTRY_GATEWAY_KEY_ACME_WEB INDUSTRY_GATEWAY_KEY_MILLWRIGHT and \
               sudo industry init, once for all of them, which makes new ones";
    assert_eq!(failed.len(), 2, "{failed:#?}");
    assert!(failed[0].starts_with(web), "{failed:#?}");
    assert_eq!(failed[1], own);
    assert!(said.is_empty(), "{said:#?}");
    // The check that an upgrade ends with says the same and passes.
    let mut lines = Vec::new();
    check_run(&h, &l, &s, &mut |x: &str| lines.push(x.to_owned())).unwrap();
    assert!(failed.iter().all(|x| lines.contains(x)), "{lines:#?}");

    let (failed, said) = told(&s, ["1", "2", "3", "3"]);
    assert!(failed.is_empty(), "{failed:#?}");
    let people = [("alice", "ALICE", "bob"), ("bob", "BOB", "alice")].map(|(a, var, b)| {
        format!(
            "developer {a}: INDUSTRY_GATEWAY_KEY_DEV_{var} is also the key of developer {b}: \
             sudo industry secrets unset INDUSTRY_GATEWAY_KEY_DEV_ALICE \
             INDUSTRY_GATEWAY_KEY_DEV_BOB, once for all of them, then sudo industry developer key \
             {a}"
        )
    });
    assert_eq!(said, people);

    let (failed, said) = told(&s, ["1", "2", "1", "1"]);
    assert_eq!((failed.len(), said.len()), (1, 2), "{failed:#?} {said:#?}");
    let both = "is also the key of developer alice and of developer bob, so";
    assert!(failed[0].contains(both), "{failed:#?}");

    assert_eq!(told(&s, ["1", "2", "3", "4"]), (vec![], vec![]));
    let own_models = l.settings().join("factories/acme-web/models.json");
    std::fs::write(own_models, "{}").unwrap();
    assert_eq!(told(&s, ["1", "1", "2", "3"]), (vec![], vec![]));
}

const WORKSHOP: &str = "[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
    model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
const OBEYA: &str = "[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
    \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n";

/// Who else holds millwright's key is given the new one: the workshop, and
/// Obeya where the settings have it.
#[test]
fn the_doctor_says_who_else_takes_the_new_key_of_millwright() {
    let (_r, l, h) = ready();
    let own = "run sudo industry init, which makes one, then sudo industry workshop create";
    let env = l.settings().join("factories/acme-web/millwright.env");
    std::fs::write(env, "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    for (more, gives) in [
        ("", ", which gives it to the workshop"),
        (
            OBEYA,
            " and sudo industry annex apply obeya, which give it to them",
        ),
    ] {
        add(&l, "industry.toml", more);
        let s = settings::load(&l.settings()).unwrap();
        let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
        let line = format!("{own}{gives}");
        assert!(e.iter().any(|x| x.ends_with(&line)), "{e:#?}");
    }
}

#[test]
fn the_doctor_tells_an_unreadable_layer_as_that() {
    let (_r, l, h) = ready();
    h.answer("systemd-creds decrypt", 1, "");
    let s = settings::load(&l.settings()).unwrap();
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.len(), 3, "each layer once: {e:#?}");
    assert!(e[0].contains("cannot decrypt industry.env"), "{e:#?}");
}

/// Millwright's layer and that of a factory with no App of its own hold no
/// secret the doctor asks for by name. One that cannot be read is told all
/// the same, as the shared one is: the doctor fails and the check that init
/// ends with says it (#3112).
#[test]
fn the_doctor_tells_an_unreadable_layer_that_it_asks_nothing_of() {
    for layer in ["millwright.env", "acme-web.env"] {
        let (_r, l, h) = ready();
        let s = settings::load(&l.settings()).unwrap();
        doctor(&h, &l, &s, &mut quiet()).unwrap();
        let at = l.credstore().join(layer);
        let read = format!("systemd-creds decrypt {}", at.display());
        h.answer(&read, 1, "");
        let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
        assert_eq!(e.len(), 1, "{layer}: {e:#?}");
        let want = format!("cannot decrypt {layer}: ");
        assert!(e[0].starts_with(&want), "{layer}: {e:#?}");
        let mut said = Vec::new();
        check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
        assert!(said.contains(&e[0]), "{layer}: {said:#?}");
    }
}

/// Adds `text` at the end of `file` in the host's settings.
fn add(l: &Layout, file: &str, text: &str) {
    let at = l.settings().join(file);
    let had = std::fs::read_to_string(&at).unwrap();
    std::fs::write(&at, format!("{had}\n{text}")).unwrap();
}

const WAREHOUSE: &str = "[archive]\ndir = \"/var/lib/industry/archive\"\n\n\
    [warehouse]\nurl = \"http://192.0.2.1:7480\"\n";
const ARCHIVE_KEY_NOT_SET: &str = "INDUSTRY_WAREHOUSE_ARCHIVE_KEY is not set: \
    printf '%s' \"$VALUE\" | sudo industry secrets set INDUSTRY_WAREHOUSE_ARCHIVE_KEY";
const OWN_APP: &str = "[adapter]\napp_id = 77\nslug = \"acme-web-app\"\n";

/// The archive job reads the key and stops without it; the gateway does not
/// read it, so its own list does not ask for it (#3112).
#[test]
fn the_doctor_names_the_warehouses_key_when_it_is_not_set() {
    let (_r, l, h) = ready();
    add(&l, "industry.toml", WAREHOUSE);
    h.answer(ARCHIVE_UNITS, 0, &[TIMER_ON, RAN_WELL].join("\n"));
    let s = settings::load(&l.settings()).unwrap();
    assert!(settings::secrets::unset(&s, |n| SECRETS.contains(n)).is_empty());
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e, [ARCHIVE_KEY_NOT_SET]);
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert!(said.iter().any(|x| x == ARCHIVE_KEY_NOT_SET), "{said:#?}");

    let held = format!("{SECRETS}INDUSTRY_WAREHOUSE_ARCHIVE_KEY=d\n");
    h.answer("systemd-creds decrypt", 0, &held);
    doctor(&h, &l, &s, &mut quiet()).unwrap();
}

/// The key of a factory's own App is in the factory's layer, and the shared
/// one does not stand in for it (#3112).
#[test]
fn the_doctor_names_a_factorys_own_app_key_when_its_layer_lacks_it() {
    let (_r, l, h) = ready();
    add(&l, "factories/acme-web/factory.toml", OWN_APP);
    let s = settings::load(&l.settings()).unwrap();
    assert!(settings::secrets::unset(&s, |n| SECRETS.contains(n)).is_empty());
    let own = l.credstore().join("acme-web.env");
    let own = format!("systemd-creds decrypt {}", own.display());
    h.answer(&own, 0, "OTHER=value-of-another\n");
    let shared = format!("{SECRETS}INDUSTRY_FACTORY_APP_KEY=value-of-the-shared\n");
    h.answer("systemd-creds decrypt", 0, &shared);
    let not_set = settings::factory_app_key("", "acme-web").unwrap_err();
    assert!(not_set.contains("INDUSTRY_FACTORY_APP_KEY --factory acme-web"));
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e, [not_set.as_str()]);
    let mut said = Vec::new();
    check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert!(said.contains(&not_set), "{said:#?}");
    assert!(!said.iter().any(|x| x.contains("value-of")), "{said:#?}");

    h.answer(&own, 0, "INDUSTRY_FACTORY_APP_KEY=value-of-its-own\n");
    doctor(&h, &l, &s, &mut quiet()).unwrap();
}

/// A factory's layer that cannot be read is told as that, and a shared one
/// that cannot be read does not hide what a factory's lacks.
#[test]
fn the_doctor_tells_each_unreadable_layer_as_that() {
    let (_r, l, h) = ready();
    add(&l, "factories/acme-web/factory.toml", OWN_APP);
    let s = settings::load(&l.settings()).unwrap();
    let own = l.credstore().join("acme-web.env");
    let own = format!("systemd-creds decrypt {}", own.display());
    h.answer(&own, 1, "");
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.len(), 1, "{e:#?}");
    assert!(e[0].contains("cannot decrypt acme-web.env"), "{e:#?}");

    h.answer(&own, 0, "");
    h.answer("systemd-creds decrypt", 1, "");
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.len(), 3, "{e:#?}");
    assert!(e[0].contains("cannot decrypt industry.env"), "{e:#?}");
    assert!(e[1].contains("cannot decrypt millwright.env"), "{e:#?}");
    assert!(e[2].contains("INDUSTRY_FACTORY_APP_KEY"), "{e:#?}");
}

/// A line that may be a value with no name is told by its layer and number,
/// in a factory's layer as in the shared one, and fails nothing (#3112).
#[test]
fn the_doctor_says_a_line_that_may_have_no_name_and_passes() {
    let (_r, l, h) = ready();
    let s = settings::load(&l.settings()).unwrap();
    let shared = format!("{SECRETS}c2VjcmV0XZhbHVl=\n");
    h.answer("systemd-creds decrypt", 0, &shared);
    let own = l.credstore().join("acme-web.env");
    let own = format!("systemd-creds decrypt {}", own.display());
    h.answer(&own, 0, "c2VjcmV0XZhbHVl==\nTEHAS_X=\n");
    let mut said = Vec::new();
    doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned())).unwrap();
    for at in [
        "note: industry.env: line 5: has nothing after its name's = but more = or what begins \
         with = or #,",
        "note: acme-web.env: line 1: has nothing after its name's = but more = or what begins \
         with = or #,",
    ] {
        let told = said.iter().filter(|x| x.starts_with(at)).count();
        assert_eq!(told, 1, "{at}: {said:#?}");
    }
    assert!(!said.iter().any(|x| x.contains("c2Vj")), "{said:#?}");
    assert!(!said.iter().any(|x| x.contains("acme-web.env: line 2")));
}

/// The doctor names a key no developer uses, but never what stands before
/// the `=` of a line told by its number alone, refused or one that may be a
/// value with no name: it may be a part of a value.
#[test]
fn doctor_names_no_refused_line_of_the_secrets_as_a_key() {
    let (_r, l, h) = ready();
    let s = with_millwright(&l, &["acme-web"]);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!(
            "{SECRETS}INDUSTRY_GATEWAY_KEY_DEV_OLD=a\nINDUSTRY_GATEWAY_KEY_DEV_c2VjcmV0=x$y\n\
             INDUSTRY_GATEWAY_KEY_DEV_bmFtZWxlc3M=\n"
        ),
    );
    let mut said = Vec::new();
    let _ = check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    assert!(
        said.iter()
            .any(|x| x.starts_with("INDUSTRY_GATEWAY_KEY_DEV_OLD is a key no developer")),
        "{said:#?}"
    );
    assert!(!said.iter().any(|x| x.contains("c2VjcmV0")), "{said:#?}");
    assert!(!said.iter().any(|x| x.contains("bmFtZWxlc3M")), "{said:#?}");
}

/// Who runs the workshop's unit is not what the check asks: `doctor` reads
/// the host's units and the container's files, and never a unit's User=
/// line. The workshop's unit starts as root and becomes the workshop's user
/// itself, naming no User=; the check moves neither way.
#[test]
fn doctor_asks_nothing_of_who_runs_the_workshop_unit() {
    let (_r, l, h) = ready();
    h.answer("systemd-creds decrypt", 0, &with_own_key());
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "success",
    );
    let s = with_millwright(&l, &["acme-web"]);
    doctor(&h, &l, &s, &mut quiet()).unwrap();
    for c in h.calls.borrow().iter() {
        assert!(
            !c.contains("industry-workshop.service"),
            "the doctor read the workshop's unit: {c}"
        );
        assert!(!c.contains("User="), "the doctor read a User= line: {c}");
    }
}

#[test]
fn units_only_reads_the_units_only_when_one_changed() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    assert!(units_only(&h, &l, None, &mut quiet()).unwrap());
    assert_eq!(h.count("systemctl daemon-reload"), 1);
    assert!(!units_only(&h, &l, None, &mut quiet()).unwrap());
    assert_eq!(h.count("systemctl daemon-reload"), 1, "nothing changed");
}

#[test]
fn a_program_the_release_leaves_out_is_taken_away_with_its_prev() {
    let r = root();
    let l = Layout::under(&r);
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in ["industry", "industry-concierge", "industry-concierge.prev"] {
        std::fs::write(l.bin().join(p), "x").unwrap();
    }
    let mut said = Vec::new();
    take_away_left_behind(&l, &["industry", "industry-concierge"], &mut |m| {
        said.push(m.to_owned())
    });
    assert!(l.bin().join("industry-concierge").is_file(), "it is listed");
    assert!(said.is_empty(), "{said:?}");
    take_away_left_behind(&l, &["industry"], &mut |m| said.push(m.to_owned()));
    assert!(!l.bin().join("industry-concierge").exists());
    assert!(!l.bin().join("industry-concierge.prev").exists());
    assert!(l.bin().join("industry").is_file(), "only the one left out");
    assert_eq!(said.len(), 2, "{said:?}");
    take_away_left_behind(&l, &["industry"], &mut |m| said.push(m.to_owned()));
    assert_eq!(said.len(), 2, "nothing there is nothing said: {said:?}");
}

#[test]
fn units_only_takes_away_the_program_left_out_with_its_prev() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("industry-concierge"), "x").unwrap();
    std::fs::write(l.bin().join("industry-concierge.prev"), "x").unwrap();
    let mut said = Vec::new();
    units_only(&h, &l, None, &mut |m| said.push(m.to_owned())).unwrap();
    let listed = industry_host::host_programs().unwrap();
    assert!(
        !listed.contains(&"industry-concierge"),
        "this release carries no concierge program"
    );
    assert!(!l.bin().join("industry-concierge").exists());
    assert!(!l.bin().join("industry-concierge.prev").exists());
    assert!(
        said.iter()
            .any(|m| m.contains("/industry-concierge: taken away")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|m| m.contains("/industry-concierge.prev: taken away")),
        "{said:?}"
    );
}

/// A host upgraded from 2.0 holds the ticket wizard's program, which 2.1
/// carries no more (#2745): the next `init --units-only` takes it away.
#[test]
fn units_only_takes_away_the_2_0_wizard_program() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("industry-wizard"), "x").unwrap();
    let mut said = Vec::new();
    units_only(&h, &l, None, &mut |m| said.push(m.to_owned())).unwrap();
    assert!(
        !industry_host::host_programs()
            .unwrap()
            .contains(&"industry-wizard")
    );
    assert!(!l.bin().join("industry-wizard").exists());
    assert!(
        said.iter()
            .any(|m| m.contains("/industry-wizard: taken away")),
        "{said:?}"
    );
}

#[test]
fn a_left_behind_program_that_cannot_be_taken_away_is_said() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    std::fs::create_dir_all(l.bin()).unwrap();
    // Something else sits where the program was: the removal fails, and
    // the run says it rather than pass it by.
    std::fs::create_dir(l.bin().join("industry-concierge")).unwrap();
    let mut said = Vec::new();
    units_only(&h, &l, None, &mut |m| said.push(m.to_owned())).unwrap();
    assert!(l.bin().join("industry-concierge").is_dir(), "still there");
    assert!(
        said.iter()
            .any(|m| m.contains("bin/industry-concierge:") && !m.contains("taken away")),
        "the failed removal was not said: {said:?}"
    );
}

#[test]
fn units_only_writes_nothing_from_settings_that_do_not_load() {
    let (_r, l, h) = ready();
    save(&l, &answers()).unwrap();
    std::fs::write(l.settings().join("industry.toml"), "not = [toml").unwrap();
    assert!(matches!(
        units_only(&h, &l, None, &mut quiet()),
        Err(Stop::Settings(_))
    ));
    assert!(!l.units().join("industry-pull.service").exists());
    assert!(!h.ran("systemctl daemon-reload"));
}

#[test]
fn elevate_loads_the_factory_layer() {
    let l = Layout::system();
    let a = elevate(&l, &l.settings(), &["create".into(), "acme-web".into()]);
    let line = a.join(" ");
    assert!(
        line.starts_with("--pipe --wait --collect --quiet --uid=industry"),
        "{line}"
    );
    assert!(line.contains("-p SupplementaryGroups=incus-admin"));
    assert!(line.contains("-p LoadCredentialEncrypted=industry.env"));
    assert!(line.contains("-p LoadCredentialEncrypted=acme-web.env"));
    assert!(
        line.ends_with(
            "industry-elevated /usr/local/bin/industry factory create acme-web --repo /var/lib/industry/settings"
        ),
        "{line}"
    );
}

#[test]
fn elevate_workshop_loads_millwrights_layer_when_there() {
    let l = Layout::system();
    let line = elevate_workshop(&l, &l.settings(), true).join(" ");
    assert!(
        line.starts_with("--pipe --wait --collect --quiet --uid=root -p"),
        "the gate's sudoers rule and key are root's: {line}"
    );
    assert!(line.contains("-p LoadCredentialEncrypted=industry.env"));
    assert!(line.contains("-p LoadCredentialEncrypted=millwright.env"));
    assert!(
        line.ends_with(
            "industry-elevated /usr/local/bin/industry workshop create --repo /var/lib/industry/settings"
        ),
        "{line}"
    );
    let without = elevate_workshop(&l, &l.settings(), false).join(" ");
    assert!(
        !without.contains("millwright.env"),
        "a layer that is not there would stop the unit: {without}"
    );
}

/// `annex apply` on a host runs as root with millwright's layer when it is
/// there, as `workshop create` does: Caddy's names are root's, and Obeya
/// shares millwright's gateway key. The name the person gave, or none, is
/// passed on as given.
#[test]
fn elevate_annex_runs_as_root_with_millwrights_layer_when_there() {
    let l = Layout::system();
    let line = elevate_annex(&l, &l.settings(), true, Some("obeya")).join(" ");
    assert!(
        line.starts_with("--pipe --wait --collect --quiet --uid=root -p"),
        "Caddy's names are root's: {line}"
    );
    assert!(line.contains("-p LoadCredentialEncrypted=millwright.env"));
    assert!(
        line.ends_with(
            "industry-elevated /usr/local/bin/industry annex apply obeya --repo /var/lib/industry/settings"
        ),
        "{line}"
    );
    let every = elevate_annex(&l, &l.settings(), false, None).join(" ");
    assert!(
        every.ends_with("industry-elevated /usr/local/bin/industry annex apply --repo /var/lib/industry/settings"),
        "{every}"
    );
    assert!(!every.contains("millwright.env"), "{every}");
}

/// The unit must not take a stop for a clean end: systemd counts a command
/// ended by SIGTERM or a like signal as a clean end and reports it as exit
/// 0, so the elevated line runs its command under a supervisor that reports
/// such an end as stopped instead (tehas-app/tehas-industry#2942).
#[test]
fn elevate_runs_the_command_under_a_stop_supervisor() {
    let l = Layout::system();
    let line = elevate(&l, &l.settings(), &["upgrade".into(), "acme-web".into()]).join(" ");
    assert!(line.contains("-- /bin/sh -c"), "{line}");
    assert!(
        line.contains("trap 'exit 143' HUP INT PIPE TERM"),
        "a stop signal must end the run as stopped: {line}"
    );
    assert!(
        line.contains("\"$@\""),
        "the command stays quoted as given: {line}"
    );
    assert!(
        line.contains("industry-elevated /usr/local/bin/industry factory upgrade acme-web --repo"),
        "the command runs guarded, not replaced: {line}"
    );
}

/// The end of an elevated run, read from the code its client gave: only
/// the stopped code is stopped. A normal success and every failure code
/// say what they said before: the run ended on its own with that code.
#[test]
fn a_stopped_run_is_told_apart_from_its_exit_codes() {
    use industry_host::creds::{End, end};
    assert!(
        matches!(end(Some(0)), End::Code(0)),
        "the done path stays done"
    );
    assert!(matches!(end(Some(1)), End::Code(1)));
    assert!(
        matches!(end(Some(78)), End::Code(78)),
        "a setting's refusal is its own"
    );
    assert!(matches!(end(Some(143)), End::Stopped));
    assert!(
        matches!(end(None), End::Stopped),
        "a client ended by a signal is a stopped run"
    );
}

/// A stopped run names the command that goes on, flags and all, and claims
/// nothing of the machine that only the work can know. One that was killed
/// says what may be left.
#[test]
fn a_stopped_run_says_it_was_stopped_and_how_to_continue() {
    use industry_host::creds::{factory_unit, killed_factory, stopped_factory, stopped_host};
    for op in ["create", "upgrade"] {
        let rest = [op, "acme", "--tag", "v9.0.0"].map(str::to_owned);
        let again = format!("sudo industry factory {op} acme --tag v9.0.0 again");
        let (stopped, killed) = (stopped_factory(&rest), killed_factory(&rest));
        assert!(stopped.contains("was stopped by a signal"), "{stopped}");
        assert!(stopped.contains("its lines above say"), "{stopped}");
        // Those may name something to wait for first.
        let last =
            format!("Go on with what the last of them names; where it names nothing, run {again}");
        assert!(stopped.ends_with(&last), "{stopped}");
        assert!(killed.contains("did not end in order"), "{killed}");
        assert!(killed.contains("may not be put back"), "{killed}");
        assert!(!killed.contains("stopped"), "{killed}");
        assert!(stopped.contains(&again) && killed.contains(&again));
        let unit = format!("industry-factory-{op}-acme-7.service");
        assert_eq!(factory_unit(&rest, 7), unit);
        let stop = industry_host::creds::stop_unit(&unit);
        let words: Vec<_> = stop.get_args().collect();
        assert_eq!(words, ["stop", unit.as_str()], "that unit alone");
    }
    // systemctl takes a pattern: no word of the command makes one.
    let odd = factory_unit(&["create".into(), "*/../x y".into()], 7);
    assert_eq!(odd, "industry-factory-create-xy-7.service");
    assert_eq!(
        stopped_host("workshop create"),
        "the run was stopped by a termination signal: run sudo industry workshop create again"
    );
}

/// Only a create and an upgrade hear the signal: any other command says that
/// it was cut, and promises no putting back.
#[test]
fn a_stopped_command_of_each_kind_says_what_it_leaves() {
    use industry_host::creds::{killed_factory, stopped_factory};
    for op in industry_host::Op::NAMES {
        let rest = [op, "acme"].map(str::to_owned);
        for said in [stopped_factory(&rest), killed_factory(&rest)] {
            let cut = said.contains("it was cut where it stood; nothing was put back");
            assert_eq!(cut, !["create", "upgrade"].contains(&op), "{said}");
            let undrain = said.contains(
                "The factory may stand drained: sudo industry factory undrain acme lets it go on",
            );
            assert_eq!(undrain, op == "drain", "{said}");
            let start = said.contains(
                "The factory is still drained and its machine may be stopped: sudo industry factory start acme, then sudo industry factory undrain acme, lets it go on",
            );
            assert_eq!(start, op == "stop", "{said}");
            assert_eq!(
                said.contains("its lines above say"),
                !cut && said.contains("stopped")
            );
            assert!(
                said.contains(&format!("sudo industry factory {op} acme ")),
                "{said}"
            );
        }
    }
}

/// The guarded line keeps the option terminator before the guard: without
/// it, words of the unit could be taken for the guarded command, and the
/// guard would guard the wrong thing (tehas-app/tehas-industry#2942).
#[test]
fn the_guarded_line_keeps_its_option_terminator() {
    let l = Layout::system();
    let factory = elevate(&l, &l.settings(), &["upgrade".into(), "acme-web".into()]).join(" ");
    assert!(
        factory.contains("-- /bin/sh -c"),
        "the terminator sits before the guard: {factory}"
    );
    let workshop = elevate_workshop(&l, &l.settings(), false).join(" ");
    assert!(
        workshop.contains("-- /bin/sh -c"),
        "the root line keeps it too: {workshop}"
    );
    let annex = elevate_annex(&l, &l.settings(), true, Some("obeya")).join(" ");
    assert!(
        annex.contains("-- /bin/sh -c"),
        "as does the annex line: {annex}"
    );
}

#[test]
fn dump_has_no_secret() {
    let r = root();
    let l = Layout::under(&r);
    save(&l, &answers()).unwrap();
    let text = std::fs::read_to_string(l.answers()).unwrap();
    assert_eq!(text, answers().to_toml());
    assert!(!text.contains("TOKEN") && !text.contains("KEY"));
}

#[test]
fn a_stopped_unit_is_started_again() {
    let (_r, l, h) = ready();
    h.answer(
        "sh -c systemctl is-enabled --quiet industry-loop.service && systemctl is-active",
        3,
        "",
    );
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert!(h.ran("systemctl enable --now industry-loop.service"));
    assert!(
        !h.ran("systemctl enable --now industry-gateway.service"),
        "a running one is left"
    );
}

#[test]
fn the_lxd_check_asks_the_packages_not_the_path() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    let calls = h.calls.borrow();
    let lxd = calls.iter().find(|c| c.contains("lxd")).unwrap();
    assert!(
        !lxd.contains("command -v"),
        "Ubuntu's lxd-installer puts a wrapper there: {lxd}"
    );
    assert!(
        lxd.contains("snap list lxd") && lxd.contains("dpkg-query"),
        "{lxd}"
    );
    drop(calls);
}

/// The checkout of `l` with `industry.toml` moved out of it, to a file of
/// the test's folder `r`, and a link to it in its place: a file root may
/// read and the industry user may not, as root would meet it.
fn linked_out(r: &Path, l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let outside = r.join("elsewhere.toml");
    std::fs::rename(&toml, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &toml).unwrap();
}

/// No copy of the settings is left in root's folder once a load is done.
fn no_copy_left(l: &Layout) {
    let left: Vec<_> = std::fs::read_dir(l.upgrade())
        .map(|it| it.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

/// Run as root, `--units-only`, which runs after every pull and at the end
/// of every upgrade, loads the settings from a copy of root's own: a link
/// in the checkout is refused with its path, and nothing is written from
/// the file it names. The host is in a folder of the test's, whose owner
/// stands in for root.
#[test]
fn units_only_refuses_a_link_in_the_checkout() {
    let (r, l, h) = ready();
    save(&l, &answers()).unwrap();
    linked_out(&r, &l);
    match units_only(&h, &l, None, &mut quiet()) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("industry.toml is a symbolic link"), "{e}");
        }
        other => panic!("not refused as a setting: {other:?}"),
    }
    assert!(!l.units().join("industry-pull.service").exists());
    assert!(!h.ran("systemctl daemon-reload"));
    no_copy_left(&l);
    // The same checkout as it was, with the file in its place, loads.
    std::fs::remove_file(l.settings().join("industry.toml")).unwrap();
    std::fs::rename(r.join("elsewhere.toml"), l.settings().join("industry.toml")).unwrap();
    assert!(units_only(&h, &l, None, &mut quiet()).unwrap());
    no_copy_left(&l);
}

/// Run as root, `init` loads the settings from a copy of root's own: a link
/// in the checkout is refused with its path.
#[test]
fn init_refuses_a_link_in_the_checkout() {
    let (r, l, h) = ready();
    linked_out(&r, &l);
    match run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()) {
        Err(Stop::Settings(e)) => {
            assert!(e.contains("industry.toml is a symbolic link"), "{e}");
        }
        other => panic!("not refused as a setting: {other:?}"),
    }
    no_copy_left(&l);
}

/// The own tag of the release the laws below install, whose installer
/// fills the folder of that name and no other.
const OWN: &str = "v8.8.8";

fn hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A release `tag` of tehas: each member of the adapter holds the tag, and
/// so does the command in its tarball.
fn tehas(tag: &str) -> Tehas {
    let body = format!("the files of {tag}\n");
    let adapter = common::carried_pin()
        .files
        .into_keys()
        .map(|name| (name, hex(body.as_bytes())))
        .collect();
    let member = provision::layout::TEHAS_FRONT_MEMBER;
    let front = industry_host::parse(&format!(
        "tag {tag}\nfile {} {member}\n",
        hex(body.as_bytes())
    ))
    .unwrap();
    let tar = common::release_tar(&[(&format!("tehas-{tag}/{member}"), body.as_bytes(), 0o755)]);
    let repo = settings::RELEASE_REPO_DEFAULT;
    let world = tehas_ports::fake::World::new().named(repo).release(
        tag,
        &[(
            provision::layout::tehas_tarball(tag).as_str(),
            tar.as_slice(),
        )],
    );
    Tehas {
        adapter: industry_host::adapter::Pin {
            tag: tag.to_owned(),
            files: adapter,
        },
        front,
        site: std::sync::Arc::new(tehas_ports::fake::FakeSite::new(&world)),
    }
}

/// The installer's work for a release named `own` that pins `pin`: the
/// files in the folder of the industry's own tag.
fn installed(l: &Layout, own: &str, pin: &industry_host::adapter::Pin) {
    let dir = industry_host::adapter::program_dir(l, own);
    for name in pin.files.keys() {
        let at = dir.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, format!("the files of {}\n", pin.tag)).unwrap();
    }
}

/// A new host with the installer's work done and nothing else: no account,
/// no folder of the pin, no `tehas`.
fn new_host(tag: &str) -> (testing::TestDir, Layout, Host) {
    let (r, l, h) = ready();
    h.until("useradd --system --create-home", "id industry", 1, "");
    let t = tehas(tag);
    installed(&l, OWN, &t.adapter);
    h.of_tehas(t);
    (r, l, h)
}

/// `tehas` stands as the command of release `tag`.
fn has_command(l: &Layout, tag: &str) {
    assert_eq!(
        std::fs::read_to_string(l.bin().join("tehas")).unwrap_or_default(),
        format!("the files of {tag}\n"),
        "no tehas command of {tag} on this host"
    );
}

/// Each line about the files or the command is said once.
fn said_once(said: &[String], tag: &str) {
    for line in [
        "the pinned adapter program, hashed where it runs",
        &format!("the front of tehas {tag}"),
    ] {
        let n = said.iter().filter(|s| s.contains(line)).count();
        assert_eq!(n, 1, "{line:?} said {n} times: {said:#?}");
    }
}

/// What every ask for the command must find: the files it is read through
/// and the account they run as.
const READY: Asked = Asked {
    folder: true,
    account: true,
};

/// The folders of the program are industry's own, and `init` opens them where
/// they stand closed: with the program to put there, and with it there already.
/// The folder above them keeps its mode.
#[test]
fn init_opens_the_folders_of_the_program_that_stand_closed() {
    use std::os::unix::fs::PermissionsExt;
    let (_r, l, h) = new_host("v9.9.9");
    let lib = industry_host::adapter::lib(&l);
    let adapter = lib.join("adapter");
    let pinned = adapter.join("v9.9.9");
    let folders = [lib.parent().unwrap().to_owned(), lib, adapter, pinned];
    for there in [false, true] {
        assert_eq!(folders[3].exists(), there);
        for at in folders.iter().filter(|at| at.exists()) {
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
        let modes = folders
            .each_ref()
            .map(|at| std::fs::metadata(at).unwrap().permissions().mode() & 0o777);
        assert_eq!(
            modes,
            [0o700, 0o755, 0o755, 0o755],
            "{modes:?}, the program there: {there}"
        );
    }
}

/// The gateway goes through `/etc/industry` and the folder of the rows file in
/// it: `init` opens both where they stand closed. The folder above and all else
/// in it, a key and the operator's folder too, keep their modes, and a link in
/// its place is left alone. The run after a settings pull does the same.
#[test]
fn init_opens_the_way_to_the_rows_file_and_no_more() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |at: &std::path::Path| std::fs::metadata(at).unwrap().permissions().mode() & 0o7777;
    let set = |at: &std::path::Path, mode| {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for linked in [false, true] {
        let (_r, l, h) = new_host("v9.9.9");
        let etc = l.root.join("etc");
        let own = etc.join("industry");
        if linked {
            std::fs::create_dir_all(etc.join("elsewhere")).unwrap();
            std::os::unix::fs::symlink("elsewhere", &own).unwrap();
        }
        let theirs = own.join("upstream/acme-web");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::create_dir_all(own.join("adapter")).unwrap();
        let mut kept = vec![(etc.clone(), 0o700)];
        for (at, closed) in [
            (own.join("adapter/listener.key"), 0o640),
            (own.join("adapter/key.pem"), 0o600),
            (theirs.join("client.key"), 0o600),
        ] {
            std::fs::write(&at, "a key").unwrap();
            kept.push((at, closed));
        }
        kept.push((theirs, 0o700));
        kept.push((own.join("upstream"), 0o700));
        for (at, closed) in &kept {
            set(at, *closed);
        }
        for pull in [false, true] {
            set(&own.join("adapter"), 0o700);
            set(&own, 0o1700);
            if pull {
                units_only(&h, &l, Some(OWN), &mut quiet()).unwrap();
            } else {
                run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
            }
            let way = [mode(&own), mode(&own.join("adapter"))].map(|m| format!("{m:o}"));
            let want = if linked { "1700" } else { "1755" };
            assert_eq!(
                way,
                [want, "755"],
                "the way in, a link: {linked}, a pull: {pull}"
            );
            for (at, closed) in &kept {
                let now = mode(at);
                assert_eq!(now, *closed, "{}: {now:o}, a link: {linked}", at.display());
            }
        }
    }
}

/// `/etc/industry` given to a group is not opened to all: the gateway's own
/// group gets in, and another's folder is left as it is.
#[test]
fn init_opens_a_folder_given_to_a_group_to_the_gateway_alone() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (_r, l, h) = new_host("v9.9.9");
    let own = l.root.join("etc/industry");
    std::fs::create_dir_all(&own).unwrap();
    let mine = std::fs::metadata(&own).unwrap().gid();
    let Some(group) = testing::second_group(mine) else {
        return;
    };
    std::os::unix::fs::chown(&own, None, Some(group)).unwrap();
    for (industry, had, want) in [
        (group, 0o750, "750"),
        (group, 0o700, "750"),
        (group + 1, 0o700, "700"),
        (group + 1, 0o750, "750"),
    ] {
        let line = format!("root:x:0:\nindustry:x:{industry}:\n");
        std::fs::write(l.root.join("etc/group"), line).unwrap();
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(had)).unwrap();
        run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
        let now = std::fs::metadata(&own).unwrap();
        let of = format!("{had:o}, the gateway's group: {}", industry == group);
        assert_eq!(format!("{:o}", now.mode() & 0o7777), want, "{of}");
        assert_eq!(now.gid(), group);
    }
}

#[test]
fn one_init_puts_the_tehas_command_on_a_new_host() {
    let (_r, l, h) = new_host("v9.9.9");
    let mut said = Vec::new();
    let out = run(
        &h,
        &l,
        Some(OWN),
        Some(answers()),
        &mut Never,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    assert_eq!(out, Outcome::Done);
    assert_eq!(h.asked_tehas(), [READY]);
    has_command(&l, "v9.9.9");
    said_once(&said, "v9.9.9");
    // The installer's folder goes once the pin's stands, and a second run
    // finds all of it done.
    assert!(!industry_host::adapter::program_dir(&l, OWN).exists());
    h.calls.borrow_mut().clear();
    run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
    assert!(!h.ran("systemctl daemon-reload"));
    has_command(&l, "v9.9.9");
}

#[test]
fn an_init_that_waits_for_a_secret_puts_the_tehas_command_there_too() {
    let (_r, l, h) = new_host("v9.9.9");
    h.answer("systemd-creds decrypt", 0, "");
    let mut said = Vec::new();
    let out = run(
        &h,
        &l,
        Some(OWN),
        Some(answers()),
        &mut Never,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    assert!(
        matches!(&out, Outcome::Waiting(n) if n.deploy_key.is_none()),
        "{out:?}"
    );
    assert_eq!(h.asked_tehas(), [READY]);
    has_command(&l, "v9.9.9");
    said_once(&said, "v9.9.9");
}

#[test]
fn an_init_that_waits_for_the_deploy_key_puts_the_tehas_command_there_too() {
    let (_r, l, h) = new_host("v9.9.9");
    h.answer(&format!("test -d {}/.git", l.settings().display()), 1, "");
    h.answer_containing("ls-remote", 1, "");
    let out = run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert!(
        matches!(&out, Outcome::Waiting(n) if n.deploy_key.is_some()),
        "{out:?}"
    );
    assert_eq!(h.asked_tehas(), [READY]);
    has_command(&l, "v9.9.9");
}

/// An upgrade to a release that pins another tehas: its installer fills
/// the folder of its own tag, and the one `init --units-only` it runs ends
/// with the new command.
#[test]
fn units_only_puts_the_command_of_a_moved_pin_there() {
    let (_r, l, h) = new_host("v9.9.9");
    run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.asked_tehas(), [READY]);
    let moved = tehas("v9.9.10");
    installed(&l, "v8.8.9", &moved.adapter);
    h.of_tehas(moved);
    let mut said = Vec::new();
    units_only(&h, &l, Some("v8.8.9"), &mut |s| said.push(s.to_owned())).unwrap();
    assert_eq!(h.asked_tehas(), [READY]);
    has_command(&l, "v9.9.10");
    said_once(&said, "v9.9.10");
}

/// The three faults that the check names `init --units-only` for: no
/// command, that of another release, and one that does not read right. It
/// ends each of them, on a host that runs the release already.
#[test]
fn units_only_lays_the_command_anew_where_the_check_refuses_it() {
    let (_r, l, h) = new_host("v9.9.9");
    run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
    let pin = tehas("v9.9.9").front;
    let refused = || industry_host::refused(&l, &pin, "x86_64");
    let link = l.bin().join("tehas");
    let front = |tag| provision::layout::tehas_front(tag);
    let missing = || std::fs::remove_file(&link).unwrap();
    let another = || {
        std::fs::remove_file(&link).unwrap();
        std::fs::write(industry_host::dir(&l).join(front("v9.9.8")), "older").unwrap();
        let to = Path::new("../lib/industry").join(front("v9.9.8"));
        std::os::unix::fs::symlink(to, &link).unwrap();
    };
    let broken = || std::fs::write(industry_host::dir(&l).join(front("v9.9.9")), "cut").unwrap();
    let faults: [(&str, &dyn Fn()); 3] = [
        ("is missing", &missing),
        ("is not the front of", &another),
        ("does not read as", &broken),
    ];
    for (says, fault) in faults {
        assert_eq!(refused(), None, "before: {says}");
        fault();
        let why = refused().unwrap_or_default();
        assert!(why.contains(says), "{says}: {why}");
        units_only(&h, &l, Some(OWN), &mut quiet()).unwrap();
        assert_eq!(refused(), None, "after: {says}");
        has_command(&l, "v9.9.9");
    }
}

/// The doctor holds the command to the sum of this program's own pin, not only
/// to its name.
#[test]
fn the_doctor_says_a_command_that_is_not_the_pinned_file() {
    let (_r, l, h) = ready();
    run(&h, &l, None, Some(answers()), &mut Never, &mut quiet()).unwrap();
    let tag = industry_host::pinned().unwrap().tag;
    let front = provision::layout::tehas_front(&tag);
    std::fs::create_dir_all(industry_host::dir(&l)).unwrap();
    std::fs::write(industry_host::dir(&l).join(&front), "cut").unwrap();
    let link = l.bin().join("tehas");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(Path::new("../lib/industry").join(&front), &link).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    let mut said = Vec::new();
    let _ = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    let says = format!("does not read as the front of tehas {tag} (");
    assert!(said.iter().any(|x| x.contains(&says)), "{said:#?}");
}

/// The adapter hosts that run are told of files put in place under them,
/// also when the run that put them there ended waiting and told nobody.
#[test]
fn files_placed_while_waiting_restart_the_adapter_hosts_when_init_finishes() {
    let (_r, l, h) = new_host("v9.9.9");
    run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap();
    let restart = "systemctl try-restart industry-adapter@";
    let dir = industry_host::adapter::program_dir(&l, "v9.9.9");
    std::fs::write(dir.join("tehas-adapter"), "broken").unwrap();
    installed(&l, OWN, &tehas("v9.9.9").adapter);
    h.answer("systemd-creds decrypt", 0, "");
    h.calls.borrow_mut().clear();
    let out = run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
    assert!(matches!(out, Outcome::Waiting(_)), "{out:?}");
    assert_eq!(h.count(restart), 0);

    h.answer("systemd-creds decrypt", 0, SECRETS);
    run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
    assert!(h.count(restart) > 0, "{:#?}", h.calls.borrow());

    h.calls.borrow_mut().clear();
    run(&h, &l, Some(OWN), None, &mut Never, &mut quiet()).unwrap();
    assert_eq!(h.count(restart), 0, "once is enough");
}

/// A command that cannot be had is said once and stops nothing; files that
/// are not the pin's stop the run before the command is asked for.
#[test]
fn a_missing_command_is_said_and_files_of_another_hash_stop_the_run() {
    let (_r, l, h) = new_host("v9.9.9");
    let t = tehas("v9.9.9");
    h.of_tehas(Tehas {
        site: tehas("v9.9.8").site,
        ..t
    });
    let mut said = Vec::new();
    let out = run(
        &h,
        &l,
        Some(OWN),
        Some(answers()),
        &mut Never,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    assert_eq!(out, Outcome::Done);
    let refusals = said
        .iter()
        .filter(|s| s.contains("read the front of tehas v9.9.9"))
        .count();
    assert_eq!(refusals, 1, "{said:#?}");
    assert!(!l.bin().join("tehas").exists());

    let (_r, l, h) = new_host("v9.9.9");
    h.of_tehas(tehas("v9.9.10"));
    let e = run(&h, &l, Some(OWN), Some(answers()), &mut Never, &mut quiet()).unwrap_err();
    assert!(
        matches!(&e, Stop::Failed(e) if e.contains("its hash is not the pin's")),
        "{e:?}"
    );
    assert_eq!(h.asked_tehas(), []);
    assert!(!l.bin().join("tehas").exists());
}

/// The same on the real release, over the network and through the real
/// child host: a root that holds only the installer's folder, one `init`,
/// and one `--units-only` on a host left by a release of another pin. A
/// person runs it with `TEHAS_SERVED_PROOF` naming a root that holds the
/// pinned adapter release under its own paths; the root is read, never
/// written.
#[test]
#[ignore]
fn the_served_init_puts_the_real_command_on_a_new_host() {
    let Some(from) = std::env::var_os("TEHAS_SERVED_PROOF") else {
        panic!("the proof stands only with TEHAS_SERVED_PROOF naming its own root");
    };
    let pin = common::carried_pin();
    let front = industry_host::pinned().unwrap();
    let release = industry_host::adapter::program_dir(&Layout::under(Path::new(&from)), &pin.tag);
    let (_r, l, h) = ready();
    let home = industry_host::adapter::program_dir(&l, &pin.tag);
    let proof = |what: &str, said: &[String]| {
        for s in said {
            eprintln!("proof: {what}: {s}");
        }
        let at = std::fs::read_link(l.bin().join("tehas")).expect("a tehas command");
        let bytes = std::fs::read(l.bin().join("tehas")).expect("a command that reads");
        assert_eq!(hex(&bytes), front.sha256, "{what}");
        assert!(industry_host::adapter::folder_holds(&home, &pin), "{what}");
        eprintln!(
            "proof: {what}: tehas is {} at {}",
            at.display(),
            hex(&bytes)
        );
    };

    copy(&release, &industry_host::adapter::program_dir(&l, OWN));
    assert!(!home.exists() && !l.bin().join("tehas").exists());
    let mut said = Vec::new();
    run(
        &h,
        &l,
        Some(OWN),
        Some(answers()),
        &mut Never,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    proof("one init", &said);

    // The host as a release of another pin leaves it: its folder and its
    // command carry that tag, and the new installer fills its own folder.
    let old = "v0.0.1";
    std::fs::rename(&home, industry_host::adapter::program_dir(&l, old)).unwrap();
    let lib = industry_host::dir(&l);
    let old_front = lib.join(provision::layout::tehas_front(old));
    std::fs::rename(
        lib.join(provision::layout::tehas_front(&front.tag)),
        &old_front,
    )
    .unwrap();
    std::fs::write(&old_front, "the command of another pin\n").unwrap();
    std::fs::remove_file(l.bin().join("tehas")).unwrap();
    std::os::unix::fs::symlink(
        Path::new("../lib/industry").join(provision::layout::tehas_front(old)),
        l.bin().join("tehas"),
    )
    .unwrap();
    copy(&release, &industry_host::adapter::program_dir(&l, "v8.8.9"));
    let mut said = Vec::new();
    units_only(&h, &l, Some("v8.8.9"), &mut |s| said.push(s.to_owned())).unwrap();
    proof("one units-only after a moved pin", &said);
    assert!(!old_front.exists(), "the command of the old pin goes");
}

/// The word that Caddy sends the workshop stands in a file of each. The
/// doctor says it neither where all is well nor where all fails.
#[test]
fn the_doctor_does_not_say_the_proxys_word() {
    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    save(&l, &a).unwrap();
    let toml = "[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
        model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    add(&l, "industry.toml", toml);
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), env).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    assert!(s.workshop.is_some());
    let word = "5ec2e7".repeat(11)[..64].to_owned();
    let caddys = l.root.join("etc/caddy");
    std::fs::create_dir_all(&caddys).unwrap();
    let name = settings::bridge::CALLER_WORD;
    std::fs::write(caddys.join("Caddyfile"), "import industry-workshop.word\n").unwrap();
    std::fs::write(
        caddys.join("industry-workshop.word"),
        format!("header_up {name} {word}\n"),
    )
    .unwrap();
    let workshop = Target::Service(provision::Service::Workshop);
    let theirs = format!("{}/{name}", service_containers::workshop::SECRETS);
    let theirs = provision::GuestPath::new(&theirs).unwrap();
    h.port().machine(&workshop, Presence::Running);
    h.port().file(&workshop, &theirs, word.as_bytes());
    for fails in [false, true] {
        if fails {
            h.answer("systemctl", 1, "");
            h.answer("systemd-creds decrypt", 1, "");
        }
        let mut said = Vec::new();
        let done = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
        let failed = done.err().unwrap_or_default();
        assert!(!fails || failed.len() > 3, "{failed:#?}");
        said.extend(failed);
        assert!(!said.is_empty());
        assert!(!said.iter().any(|x| x.contains(&word)), "{said:#?}");
    }
    assert!(!h.calls.borrow().iter().any(|c| c.contains(&word)));
}

/// The doctor says where Caddy and the workshop have two words, with the
/// workshop or the program at the people's address, and what the program had of
/// requests past the proxy where that has it. It fails for none of these. A
/// container that does not run is asked neither, and the check that `init` and
/// an upgrade end with says neither: the upgrade makes the word after it.
#[test]
fn the_doctor_says_that_the_word_is_off_and_what_came_past_the_proxy() {
    use service_containers::workshop::{PAST_PROXY_SH, ServedBy};

    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    save(&l, &a).unwrap();
    let toml = "[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
        model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    add(&l, "industry.toml", toml);
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), env).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    let caddys = l.root.join("etc/caddy");
    std::fs::create_dir_all(&caddys).unwrap();
    std::fs::write(caddys.join("Caddyfile"), "import industry-workshop.word\n").unwrap();
    let name = settings::bridge::CALLER_WORD;
    let ours = format!("header_up {name} {}\n", "ab".repeat(32));
    std::fs::write(caddys.join("industry-workshop.word"), ours).unwrap();
    let workshop = Target::Service(provision::Service::Workshop);
    let theirs = format!("{}/{name}", service_containers::workshop::SECRETS);
    let theirs = provision::GuestPath::new(&theirs).unwrap();
    h.port().machine(&workshop, Presence::Running);
    let other = "cd".repeat(32);
    h.port().file(&workshop, &theirs, other.as_bytes());
    let log = |code: i32, line: &str| {
        h.port().answer(
            &workshop,
            &provision::Who::Root,
            &provision::GuestCommand::new("sh", &["-c", PAST_PROXY_SH, "past-proxy"]).unwrap(),
            &[provision::Ran {
                ended: provision::Ended::Exit(code),
                stdout: line.as_bytes().to_vec(),
                said: String::new(),
            }],
        );
    };
    let kinds = |said: &[String]| {
        [
            "have two words",
            "past industry's proxy: ",
            "could not be read",
        ]
        .map(|words| said.iter().any(|x| x.contains(words)))
    };
    let asked = |by| {
        let mut said = Vec::new();
        let done = industry_host::doctor_served_by(by, &h, &l, &s, &mut |x: &str| {
            said.push(x.to_owned());
        });
        let failed = done.err().unwrap_or_default();
        assert_eq!(kinds(&failed), [false; 3], "{failed:#?}");
        kinds(&said)
    };
    let one = "a request came past industry's proxy, from another address";
    log(0, one);
    assert_eq!(asked(ServedBy::Program), [true, true, false]);
    log(1, one);
    assert_eq!(asked(ServedBy::Program), [true, true, true]);
    assert_eq!(asked(ServedBy::Workshop), [true, false, false]);
    let mut said = Vec::new();
    let _ = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    assert!(kinds(&said)[0], "{said:#?}");
    said.clear();
    let _ = check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    assert_eq!(kinds(&said), [false; 3], "{said:#?}");
    h.port().machine(&workshop, Presence::Stopped);
    assert_eq!(asked(ServedBy::Program), [false; 3], "it does not run");
}

/// On a host with names and no [workshop] what an upgrade runs writes Caddy's
/// names, and makes no key, writes no word's file and no record of Obeya, and
/// says nothing of it: also where a key and the container are left from before.
#[test]
fn without_a_workshop_an_upgrade_writes_the_names_and_nothing_of_obeyas_key() {
    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    run(&h, &l, None, Some(a), &mut Never, &mut quiet()).unwrap();
    let key = "INDUSTRY_ANNEX_OBEYA_KEY=left-key-0123456789abcdef0123456789abcdef\n";
    h.answer("systemd-creds decrypt", 0, key);
    for on in [provision::Service::Workshop, provision::Service::Obeya] {
        h.port().machine(&Target::Service(on), Presence::Running);
    }
    std::fs::remove_file(l.caddy_started()).unwrap();
    h.calls.borrow_mut().clear();
    let calls = h.port().calls().len();
    let mut said = Vec::new();
    units_only(&h, &l, None, &mut |x: &str| said.push(x.to_owned())).unwrap();
    assert_eq!(h.count("systemctl restart caddy"), 1, "it writes the names");
    assert_eq!(h.count("systemd-creds"), 0);
    let s = settings::load(&l.settings()).unwrap();
    assert!(s.workshop.is_none());
    service_containers::first_annex_key(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    let done = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    said.extend(done.err().unwrap_or_default());
    let of_it = |x: &&String| x.to_lowercase().contains("obeya");
    assert_eq!(said.iter().find(of_it), None);
    assert!(!l.root.join("etc/caddy/industry-workshop.word").exists());
    assert!(!l.root.join("etc/industry/obeya-key").exists());
    let touched = h.port().calls().into_iter().skip(calls);
    let writes = |c: &Call| matches!(c, Call::Put(..) | Call::Remove(..) | Call::RemoveFile(..));
    assert_eq!(touched.filter(writes).count(), 0);
}

/// The doctor says it where Obeya goes by another key than industry's secrets
/// have, in whichever layer the one that counts stands, and never a key. The
/// check that an upgrade ends with does not: the upgrade gives it after that.
#[test]
fn the_doctor_says_that_obeya_goes_by_its_earlier_key() {
    let (_r, l, h) = ready();
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    save(&l, &a).unwrap();
    let toml = "[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
        model = \"qwen3.8-flash-next\"\npool = \"main\"\nannexes = [\"obeya\"]\n\
        \n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
        \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    add(&l, "industry.toml", toml);
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), env).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    let word = l.root.join("etc/caddy/industry-workshop.word");
    std::fs::create_dir_all(word.parent().unwrap()).unwrap();
    let name = settings::view::annex::ANNEX_OBEYA_KEY;
    let line = format!("header_up x-industry-caller-word {}\n", "ab".repeat(32));
    let first = "# Caddy's log leaves this word out.\n";
    let second = "# Obeya's key: made anew by 2.3.\n";
    let key = |n: &str| format!("key-{n}-0123456789abcdef0123456789abcdef");
    let has = |on: provision::Service, path: &str, text: String| {
        let on = Target::Service(on);
        h.port().machine(&on, Presence::Running);
        let path = provision::GuestPath::new(path).unwrap();
        h.port().file(&on, &path, text.as_bytes());
    };
    let theirs = format!("{}/{name}", service_containers::workshop::SECRETS);
    let gives = |n: &str| {
        has(
            provision::Service::Workshop,
            &theirs,
            format!("{}\n", key(n)),
        )
    };
    let obeyas = |n: &str| {
        let text = format!("{name}={}\n", key(n));
        has(provision::Service::Obeya, "/etc/tehas-obeya/key.env", text);
    };
    let layers = |shared: &str, own: Option<&str>| {
        let text = |n: &str| format!("{name}={}\n", key(n));
        h.answer("systemd-creds decrypt", 0, &text(shared));
        h.answer_containing("/millwright.env -", 0, &own.map(text).unwrap_or_default());
    };
    let new = "Obeya's key is to be made new. This does it: sudo industry workshop create";
    let earlier = "Obeya still goes by its earlier key, so it and the workshop refuse each \
                   other. This gives it the new one: sudo industry annex apply obeya";
    let create = "the workshop does not go by the key for Obeya that industry's secrets have. \
                  This gives it to the workshop and to Obeya: sudo industry workshop create";
    let says = |want: Option<&str>, what: &str| {
        let mut said = Vec::new();
        let done = doctor(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
        assert!(
            !said.iter().any(|x| x.contains("key-")),
            "{what}: {said:#?}"
        );
        let failed = done.err().unwrap_or_default();
        let of_it = |x: &&String| [new, earlier, create].contains(&x.as_str());
        assert_eq!(
            failed.iter().find(of_it),
            None,
            "{what}: it does not fail for it"
        );
        let told: Vec<&String> = said.iter().filter(of_it).collect();
        assert_eq!(
            told,
            want.into_iter().collect::<Vec<_>>(),
            "{what}: {said:#?}"
        );
        said.clear();
        let _ = check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
        assert_eq!(said.iter().find(of_it), None, "{what}: an upgrade's check");
    };
    layers("one", None);
    gives("one");
    std::fs::write(&word, format!("{first}{line}")).unwrap();
    says(None, "no container of Obeya");
    obeyas("one");
    says(Some(new), "no second line");
    std::fs::write(&word, format!("{first}{second}{line}")).unwrap();
    says(None, "one key");
    obeyas("before");
    says(Some(earlier), "Obeya has another");
    layers("one", Some("two"));
    says(Some(create), "millwright's layer counts");
    gives("two");
    says(Some(earlier), "and Obeya has another");
    obeyas("two");
    says(None, "one key, of millwright's layer");

    // Without a workshop nothing is said of the key, whatever stands there.
    let mut without = s.clone();
    without.workshop = None;
    obeyas("before");
    for text in [format!("{first}{line}"), format!("{first}{second}{line}")] {
        std::fs::write(&word, text).unwrap();
        let mut said = Vec::new();
        let done = doctor(&h, &l, &without, &mut |x: &str| said.push(x.to_owned()));
        said.extend(done.err().unwrap_or_default());
        let of_it = |x: &&String| [new, earlier, create].contains(&x.as_str());
        assert_eq!(said.iter().find(of_it), None);
    }
}

/// The doctor asks the workshop's fence as each user behind it, and fails
/// with the command that brings it: also in a workshop of an older release,
/// whose program knows no such question. An upgrade's own check, which runs
/// before the workshop is brought up to date, says nothing of it.
#[test]
fn the_doctor_asks_the_workshops_fence_as_each_user_behind_it() {
    let (_r, l, h) = ready();
    provision::layout::save(&l, &answers()).unwrap();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let fence = |e: Result<(), Vec<String>>| -> Vec<String> {
        let e = e.err().unwrap_or_default().into_iter();
        e.filter(|x| x.contains("network fence")).collect()
    };
    assert_eq!(
        fence(doctor(&h, &l, &s, &mut quiet())),
        [""; 0],
        "none here"
    );

    let workshop = Target::Service(provision::Service::Workshop);
    h.port().machine(&workshop, Presence::Running);
    assert_eq!(fence(doctor(&h, &l, &s, &mut quiet())), [""; 0], "it holds");

    for status in [78, 75, 64] {
        h.port().guest(move |_, run, _, _| {
            let asks = run.cmd.args().first().is_some_and(|a| a == "fence");
            asks.then(|| provision::Ran {
                ended: provision::Ended::Exit(status),
                stdout: Vec::new(),
                said: "usage".to_owned(),
            })
        });
        let told = fence(doctor(&h, &l, &s, &mut quiet()));
        assert_eq!(told.len(), 1, "{told:#?}");
        assert!(told[0].contains("mill-"), "{told:#?}");
        // A program that knows no such question starts them all the same.
        let open = told[0].contains("the chat is not fenced");
        assert_eq!(open, status == 64, "{told:#?}");
        assert_eq!(told[0].contains("without a network"), status == 75);
        let create = told[0].contains("sudo industry workshop create");
        assert_eq!(create, status != 75, "{told:#?}");
        let mut said = Vec::new();
        let done = check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
        said.extend(done.err().unwrap_or_default());
        assert!(
            !said.iter().any(|x| x.contains("network fence")),
            "{said:#?}"
        );
    }
    let asked = h.port().calls().into_iter().filter_map(|c| match c {
        Call::Exec(_, run, _) if run.cmd.args().first().is_some_and(|a| a == "fence") => {
            Some((run.who, run.cmd.args().to_vec()))
        }
        _ => None,
    });
    let mut users = std::collections::BTreeSet::new();
    for (who, args) in asked {
        assert_eq!(args, ["fence", "--refused", "192.0.2.1"]);
        let provision::Who::User { name, .. } = who else {
            panic!("asked as root");
        };
        users.insert(name.as_str().to_owned());
    }
    assert!(users.remove("mill-96de3724"), "{users:?}");
    // Asked where the factory's own is not set up: does the one of before hold?
    assert!(users.remove("workshop-agent"), "{users:?}");
    // The factory's own repository has a row and the settings' has one, and
    // each host a user.
    assert_eq!(users.len(), 2, "{users:?}");
    assert!(
        users.iter().all(|u| u.starts_with("tehas-ad-")),
        "{users:?}"
    );
}

/// The doctor names each factory of the chat whose MCP key is to be renewed,
/// until another is set and the factory has that very key from an install that
/// ended. Where the factory has another key, or does not say, the doctor says
/// so and not that it is done. The check an upgrade ends with says nothing of it.
#[test]
fn the_doctor_names_a_factory_whose_key_is_from_before_the_split() {
    const OLD: &str = "mcpkey-acme-web-of-before-0123456789";
    const NEW: &str = "mcpkey-acme-web-of-after-0123456789";
    const KEPT: &str =
        "acme-web 0555991334252dfc867cec735187cba55fdd98ddcc0f035ccb47865d6f811f83\n";
    let (r, l, h) = ready();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let kept = l.root.join("var/lib/industry-chat-keys");
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    let acme = Target::Factory(MachineName::new("acme-web").unwrap());
    h.port().machine(&acme, Presence::Running);
    // The factory's own file, asked with the very command it would run.
    let own = r.path().join("tehas-env");
    let file = own.clone();
    h.port().guest(move |on, run, _, _| {
        let args = run.cmd.args();
        let at = args
            .iter()
            .position(|a| a.ends_with("/.config/tehas/env"))?;
        assert_eq!(on.name(), "acme-web");
        assert!(matches!(run.who, provision::Who::User { .. }));
        let mut args = args.to_vec();
        args[at] = file.display().to_string();
        let out = std::process::Command::new("sh")
            .args(&args)
            .output()
            .unwrap();
        Some(provision::Ran {
            ended: provision::Ended::Exit(out.status.code().unwrap()),
            stdout: out.stdout,
            said: String::new(),
        })
    });
    let ended = provision::Install::Done("v3.0.0".to_owned());
    let begun = provision::Install::Begun("v3.0.0".to_owned());
    let not_known = "whether the factory has it is not known";
    let create = "sudo industry factory create acme-web";
    for (what, key, install, has, says) in [
        (
            Some(KEPT),
            OLD,
            &ended,
            Some(OLD),
            vec!["sudo industry secrets renew acme-web"],
        ),
        (
            Some(KEPT),
            NEW,
            &begun,
            Some(NEW),
            vec!["the old one goes on working"],
        ),
        (
            Some(KEPT),
            NEW,
            &ended,
            Some(OLD),
            vec!["the factory does not have it", create],
        ),
        (Some(KEPT), NEW, &ended, None, vec![not_known, create]),
        (Some(KEPT), NEW, &ended, Some(NEW), vec![]),
        (None, OLD, &ended, Some(OLD), vec![]),
    ] {
        let _ = std::fs::remove_file(&kept);
        if let Some(text) = what {
            std::fs::write(&kept, text).unwrap();
        }
        let line = has.map(|k| format!("TEHAS_MCP=1\nTEHAS_MCP_KEYS={k}\n"));
        std::fs::write(&own, line.unwrap_or_default()).unwrap();
        let secrets = format!("{SECRETS}INDUSTRY_MCP_KEY_ACME_WEB={key}\n");
        h.answer("systemd-creds decrypt", 0, &secrets);
        provision::install_write(&h, "acme-web", install).unwrap();
        let of_it = |x: &&String| x.starts_with("factory acme-web: its") && x.contains("MCP key");
        let failed = doctor(&h, &l, &s, &mut quiet()).err().unwrap_or_default();
        let line = failed.iter().find(of_it);
        assert_eq!(
            line.is_some(),
            !says.is_empty(),
            "{install:?} {has:?}: {failed:#?}"
        );
        for word in says {
            assert!(line.unwrap().contains(word), "{word}: {line:?}");
        }
        for key in [OLD, NEW] {
            assert!(!failed.iter().any(|l| l.contains(key)), "the key is shown");
        }
        let check = check_run(&h, &l, &s, &mut quiet())
            .err()
            .unwrap_or_default();
        assert!(!check.iter().any(|l| of_it(&l)), "{check:#?}");
    }
}

/// Secrets that do not read leave open which keys are to be renewed, and the
/// doctor says that it could not look, where there is a key to look for.
#[test]
fn the_doctor_says_that_it_could_not_look_for_the_keys() {
    let (_r, l, h) = ready();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let kept = l.root.join("var/lib/industry-chat-keys");
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    h.answer("systemd-creds decrypt", 1, "");
    for there in [true, false] {
        if there {
            std::fs::write(&kept, "acme-web 0\n").unwrap();
        } else {
            std::fs::remove_file(&kept).unwrap();
        }
        let failed = doctor(&h, &l, &s, &mut quiet()).err().unwrap_or_default();
        let open = |x: &String| x.contains("MCP key from before") && x.contains("is not known");
        assert_eq!(failed.iter().any(open), there, "{failed:#?}");
    }
}

/// `secrets renew` sets a new key in industry's layer and marks the factory's
/// install as begun first, so that the upgrade that follows gives it. It says
/// until when the old key works and from when the chat stands still. Stopped
/// halfway the layer is as it was, and run twice it holds one key. The key is
/// in no word said and in no argument.
#[test]
fn a_renewed_key_is_one_key_and_is_shown_nowhere() {
    const NAME: &str = "INDUSTRY_MCP_KEY_ACME_WEB";
    let (_r, l, h) = ready();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let acme = Target::Factory(MachineName::new("acme-web").unwrap());
    h.port().machine(&acme, Presence::Running);
    let done = provision::Install::Done("v3.0.0".to_owned());
    provision::install_write(&h, "acme-web", &done).unwrap();
    let begun = || provision::install_read(&h, "acme-web").unwrap();
    let mut key = "mcpkey-acme-web-of-before-0123456789".to_owned();
    let written = || {
        let inputs = h.inputs.borrow();
        let of = |(line, _): &&(String, Vec<u8>)| line.contains("encrypt --name=industry.env");
        let last = inputs.iter().rfind(of).unwrap();
        String::from_utf8(last.1.clone()).unwrap()
    };
    // Neither the factory nor millwright has a layer of its own.
    for layer in ["acme-web.env", "millwright.env"] {
        let at = l.credstore().join(layer);
        h.answer(&format!("test -e {}", at.display()), 1, "");
    }

    let layer = format!("{SECRETS}{NAME}={key}\n");
    h.answer("systemd-creds decrypt", 0, &layer);
    h.answer("systemd-creds encrypt", 1, "");
    creds::renew(&h, &l, &s, "acme-web", &mut quiet()).unwrap_err();
    assert_eq!(
        begun(),
        Some(provision::Install::Begun("v3.0.0".to_owned()))
    );

    h.answer("systemd-creds encrypt", 0, "");
    for _ in 0..2 {
        let mut said = Vec::new();
        creds::renew(&h, &l, &s, "acme-web", &mut |x: &str| {
            said.push(x.to_owned())
        })
        .unwrap();
        let text = written();
        let of: Vec<_> = text.lines().filter_map(|x| x.strip_prefix(NAME)).collect();
        let [new] = of[..] else {
            panic!("{} keys", of.len())
        };
        let new = new.trim_start_matches('=').to_owned();
        assert!(new.len() == 40 && new != key);
        let all = said.join("\n");
        assert!(all.contains("goes on working until sudo industry factory upgrade acme-web"));
        assert!(
            all.contains("workshop create the chat of acme-web stands still"),
            "{all}"
        );
        let calls = h.calls.borrow().join("\n");
        for key in [&key, &new] {
            assert!(!all.contains(key.as_str()) && !calls.contains(key.as_str()));
        }
        h.answer("systemd-creds decrypt", 0, &text);
        key = new;
    }
    let e = creds::renew(&h, &l, &s, "acme-api", &mut quiet()).unwrap_err();
    assert!(e.contains("no factory of [workshop]"), "{e}");
}

/// While a create or an upgrade of the factory runs, `secrets renew` is refused
/// with its words, and neither the layer nor the mark of the install changes.
#[test]
fn a_key_is_not_renewed_while_the_factory_changes() {
    let (_r, l, h) = ready();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let acme = Target::Factory(MachineName::new("acme-web").unwrap());
    h.port().machine(&acme, Presence::Running);
    let done = provision::Install::Done("v3.0.0".to_owned());
    provision::install_write(&h, "acme-web", &done).unwrap();
    for layer in ["acme-web.env", "millwright.env"] {
        let at = l.credstore().join(layer);
        h.answer(&format!("test -e {}", at.display()), 1, "");
    }
    let layer = format!("{SECRETS}INDUSTRY_MCP_KEY_ACME_WEB=mcpkey-of-before-0123456789\n");
    h.answer("systemd-creds decrypt", 0, &layer);
    let wrote = || h.count("systemd-creds encrypt");
    let before = wrote();

    let held = provision::lifecycle::change_lock(&l, "acme-web").unwrap();
    let mut said = Vec::new();
    let mut say = |x: &str| said.push(x.to_owned());
    let e = creds::renew(&h, &l, &s, "acme-web", &mut say).unwrap_err();
    assert_eq!(
        e,
        "a create or upgrade of acme-web runs: this changed nothing"
    );
    assert_eq!(said, Vec::<String>::new());
    assert_eq!(wrote(), before);
    assert_eq!(provision::install_read(&h, "acme-web").unwrap(), Some(done));

    drop(held);
    let held = provision::lifecycle::drain_lock(&l, "acme-web").unwrap();
    let e = creds::renew(&h, &l, &s, "acme-web", &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        "a drain or undrain of acme-web runs: this changed nothing"
    );
    drop(held);
    creds::renew(&h, &l, &s, "acme-web", &mut quiet()).unwrap();
    assert_eq!(wrote(), before + 1);
}

/// An adapter host that `workshop create` has not made yet has no user in the
/// container to ask as: the doctor says that of the host, and not that the
/// chat, whose own fence holds, is not fenced.
#[test]
fn an_adapter_host_not_made_yet_is_not_an_unfenced_chat() {
    let (_r, l, h) = ready();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let workshop = Target::Service(provision::Service::Workshop);
    h.port().machine(&workshop, Presence::Running);
    h.port().guest(|_, run, _, _| {
        let asks = run.cmd.args().first().is_some_and(|a| a == "fence");
        let host = matches!(&run.who, provision::Who::User { name, .. }
            if name.as_str().starts_with("tehas-ad-"));
        (asks && host).then(|| provision::Ran {
            ended: provision::Ended::Exit(1),
            stdout: Vec::new(),
            said: "runuser: the user does not exist".to_owned(),
        })
    });
    let told = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    let fence: Vec<_> = told
        .iter()
        .filter(|x| x.contains("network fence"))
        .collect();
    assert_eq!(fence.len(), 1, "{told:#?}");
    assert!(fence[0].contains("is not set up yet for tehas-ad-"));
    assert!(!fence[0].contains("the chat"), "{fence:#?}");
    assert!(fence[0].contains("sudo industry workshop create"));
}

/// The doctor asks for each factory of the chat, one alone too, whether
/// anything listens for its sessions, as after a `create` that was cut, and
/// names the command that mends it. No answer is said as that. The chat of an
/// earlier release has one socket, which is enough, and one fence, so its chat
/// is not called unfenced; a workshop that is stopped is not asked.
#[test]
fn the_doctor_names_a_chat_that_cannot_start() {
    const OWN: &str = "industry-agent-96de3724.socket";
    const BEFORE: &str = "industry-agent.socket";
    let (_r, l, h) = ready();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    assert_eq!(s.workshop.as_ref().unwrap().factories, ["acme-web"]);
    let workshop = Target::Service(provision::Service::Workshop);
    let cannot = "the chat of acme-web cannot start: sudo industry workshop create";
    let unknown = "whether the chat of acme-web can start is not known";
    let sees = "the chat of acme-web cannot start, and its agent says \"the agent's 'own' [31mwords\": \
                sudo industry workshop create; ";
    let mute = "the chat of acme-web cannot start, and its agent says nothing: sudo industry \
                workshop create; ";
    let words = "the agent's \"own\" \u{1b}[31mwords\nand a second line\n";
    // How the question ends for the factory's socket, for the one of before,
    // whether the fence of before holds, and what the agent answers of the look,
    // which is asked only where somebody listens, and in which words.
    for (at, own, before, fence, (look, words), says) in [
        (Presence::Running, 0, 3, 0, (0, ""), None),
        (Presence::Running, 0, 3, 0, (77, words), Some(sees)),
        (Presence::Running, 0, 3, 0, (77, "\n"), Some(mute)),
        (Presence::Running, 0, 3, 0, (75, ""), Some(unknown)),
        (Presence::Running, 3, 3, 0, (77, words), Some(cannot)),
        (Presence::Running, 4, 4, 0, (0, ""), Some(cannot)),
        (Presence::Running, 1, 3, 0, (0, ""), Some(unknown)),
        (Presence::Running, 3, 0, 1, (77, words), None),
        (Presence::Stopped, 3, 3, 1, (77, words), None),
    ] {
        h.port().machine(&workshop, at);
        h.port().guest(move |_, run, _, _| {
            let args = run.cmd.args();
            let asks = |unit: &str| args.iter().any(|a| a == unit);
            let mill = matches!(&run.who, provision::Who::User { name, .. }
                if name.as_str().starts_with("mill-"));
            let ended = if args.first().is_some_and(|a| a == "fence") {
                if mill { fence } else { 0 }
            } else if asks("is-active") && asks(OWN) {
                own
            } else if asks("is-active") && asks(BEFORE) {
                before
            } else if args.first().is_some_and(|a| a == "look") {
                assert_eq!(args[1..], ["--socket", "/run/industry-agent-96de3724.sock"]);
                assert!(matches!(&run.who, provision::Who::User { name, .. }
                    if name.as_str() == "millwright"));
                look
            } else {
                return None;
            };
            Some(provision::Ran {
                ended: provision::Ended::Exit(ended),
                stdout: words.into(),
                said: String::new(),
            })
        });
        let failed = doctor(&h, &l, &s, &mut quiet()).err().unwrap_or_default();
        let of_it: Vec<_> = failed
            .iter()
            .filter(|x| x.contains("the chat of"))
            .collect();
        assert_eq!(of_it.len(), usize::from(says.is_some()), "{of_it:#?}");
        if let Some(says) = says {
            assert!(of_it[0].starts_with(says), "{of_it:#?}");
            assert!(!of_it[0].contains("second line"), "{of_it:#?}");
        }
        assert!(
            !failed.iter().any(|x| x.contains("not fenced")),
            "{failed:#?}"
        );
        let unset = failed
            .iter()
            .any(|x| x.contains("is not set up yet for mill-96de3724"));
        assert_eq!(unset, before == 0, "{failed:#?}");
        let check = check_run(&h, &l, &s, &mut quiet())
            .err()
            .unwrap_or_default();
        assert!(
            !check.iter().any(|x| x.contains("the chat of")),
            "{check:#?}"
        );
    }
}

/// A workshop that is stopped, or whose `[workshop]` is taken out of the
/// settings while its container is there, is not asked: `workshop create`
/// would have nothing to mend.
#[test]
fn the_doctor_asks_no_fence_of_a_workshop_that_is_stopped_or_left_out() {
    let (_r, l, h) = ready();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    let without = settings::load(&l.settings()).unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let with = settings::load(&l.settings()).unwrap();
    let workshop = Target::Service(provision::Service::Workshop);
    h.port().guest(|_, run, _, _| {
        let asks = run.cmd.args().first().is_some_and(|a| a == "fence");
        asks.then(|| provision::Ran {
            ended: provision::Ended::Exit(78),
            stdout: Vec::new(),
            said: String::new(),
        })
    });
    for (at, s) in [(Presence::Running, &without), (Presence::Stopped, &with)] {
        h.port().machine(&workshop, at);
        let told = doctor(&h, &l, s, &mut quiet()).err().unwrap_or_default();
        assert!(
            !told.iter().any(|x| x.contains("network fence")),
            "{told:#?}"
        );
    }
}

/// The settings check asks the workshop for its fence where the program an
/// upgrade unpacked runs it, before anything is replaced: a person's own
/// check, from the program in place, asks the workshop nothing.
#[test]
fn the_check_an_upgrade_asks_first_looks_at_the_workshops_nftables() {
    let (_r, l, h) = ready();
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), "").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let workshop = Target::Service(provision::Service::Workshop);
    h.port().machine(&workshop, Presence::Running);
    h.port().guest(|_, run, _, _| {
        let asks = run.cmd.args().iter().any(|a| a.contains("nftables"));
        asks.then(|| provision::Ran {
            ended: provision::Ended::Exit(69),
            stdout: Vec::new(),
            said: String::new(),
        })
    });
    let program = |at: std::path::PathBuf| {
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("industry"), "").unwrap();
        at.join("industry")
    };
    let asked = |exe: &Path, s: &settings::Settings| {
        let within = service_containers::NFTABLES_BOUND;
        industry_host::upgrade::fence_refused(&h, &l, s, exe, within)
    };
    let place = program(l.root.join("usr/local/bin"));
    assert_eq!(asked(&place, &s), None);
    assert_eq!(h.port().calls(), [], "a person's check asks nothing");
    for at in [
        l.upgrade().join("release/new/x/bin"),
        l.home().join("upgrade/new"),
    ] {
        let exe = program(at);
        let why = asked(&exe, &s).expect("the upgrade is stopped");
        assert!(why.contains("nftables"), "{why}");
        let mut none = s.clone();
        none.workshop = None;
        assert_eq!(asked(&exe, &none), None);
    }
}

/// The doctor names a factory whose records its session does not reach, with
/// the setting; the check an upgrade ends with says nothing of it.
#[test]
fn the_doctor_names_a_factory_whose_records_are_elsewhere() {
    let (_r, l, h) = ready();
    let env = l.settings().join("factories/acme-web/millwright.env");
    std::fs::write(env, "MW_MCP_URL=https://acme-web.example.org/mcp\n").unwrap();
    add(&l, "industry.toml", WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let workshop = Target::Service(provision::Service::Workshop);
    h.port().machine(&workshop, Presence::Running);
    let named = |x: &String| {
        x.starts_with("factory acme-web: its session in the chat does not read")
            && x.contains("MW_MCP_URL in factories/acme-web/millwright.env")
            && x.contains("init --preseed")
            && x.contains("take acme-web out of [workshop] factories")
    };
    let e = doctor(&h, &l, &s, &mut quiet()).unwrap_err();
    assert_eq!(e.iter().filter(|x| named(x)).count(), 1, "{e:#?}");
    let mut said = Vec::new();
    let done = check_run(&h, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    said.extend(done.err().unwrap_or_default());
    assert!(!said.iter().any(named), "{said:#?}");
}

/// Doctor says when a public and a private repository share the workshop,
/// what the chat does not do there and which line lifts it, for a project, a
/// backlog and a component. It names the line while it stands, and a
/// repository that cannot be asked. Where all are of one kind it says
/// nothing.
#[test]
fn doctor_says_when_public_and_private_share_the_workshop() {
    const SET: &str = "industry.toml: [workshop] public_text is true: the chat may write text on a public repository";
    let beside = format!("{SET} though the workshop also holds a private one");
    let shared = |public: &str, private: &str| {
        format!(
            "public and private repositories share the workshop: {public} public, {private} private. On a public one the chat opens, edits, comments on and closes nothing: it gives you the text to post yourself. It reads there and sets labels as before. `public_text = true` under [workshop] in industry.toml lifts this"
        )
    };
    let web = "acme/web";
    let backlog = ("MW_BACKLOG=acme/backlog\n", "acme/backlog");
    let parts = ("MW_COMPONENTS=parts=acme/parts\n", "acme/parts");
    for ((env, other), private, public_text, says) in [
        (
            backlog,
            vec!["acme/backlog"],
            false,
            vec![shared(web, "acme/backlog")],
        ),
        (
            parts,
            vec!["acme/parts"],
            false,
            vec![shared(web, "acme/parts")],
        ),
        (parts, vec![web], false, vec![shared("acme/parts", web)]),
        (backlog, vec![], false, vec![]),
        (backlog, vec![web, "acme/backlog"], false, vec![]),
        (backlog, vec![web], true, vec![beside]),
        (backlog, vec![], true, vec![SET.to_owned()]),
    ] {
        let (_r, l, h) = ready();
        for repo in private {
            let _ = h.1.world(repo).private();
        }
        let s = with_workshop(&l, env, public_text);
        let mut said = Vec::new();
        let _ = doctor(&h, &l, &s, &mut |line: &str| said.push(line.to_owned()));
        said.retain(|line| line.contains("workshop") && line.contains("public"));
        assert_eq!(said, says, "{env}{other}");
    }
    let (_r, l, h) = ready();
    let facts = tehas_ports::fake::Op::CodeHost(tehas_ports::fake::CodeHostOp::Facts);
    let fault = tehas_ports::fake::Fault::Timeout;
    h.1.fail(web, facts, fault);
    let mut said = Vec::new();
    let s = with_workshop(&l, backlog.0, false);
    let _ = doctor(&h, &l, &s, &mut |line: &str| said.push(line.to_owned()));
    let unknown = said.iter().filter(|l| {
        l.starts_with("whether acme/web is public is not known: ")
            && l.ends_with(
                ". Where the gateway cannot read it either, it holds the chat's text back",
            )
    });
    assert_eq!(unknown.count(), 1, "{said:#?}");
}

/// The settings of `l` with acme-web on a workshop, `env` as its
/// `millwright.env`.
fn with_workshop(l: &Layout, env: &str, public_text: bool) -> settings::Settings {
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), env).unwrap();
    let mut s = settings::load(&l.settings()).unwrap();
    s.factories.get_mut("acme-web").unwrap().repo = "acme/web".to_owned();
    s.workshop = Some(settings::Workshop {
        annexes: Vec::new(),
        listen: "0.0.0.0:8490".parse().unwrap(),
        factories: vec!["acme-web".to_owned()],
        pass_minutes: 10,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        model: "m".to_owned(),
        pool: "main".to_owned(),
        public_text,
        url: None,
        tickets: settings::Tickets::Labels,
        senders: Default::default(),
    });
    s
}

/// A host whose machines are asked over the real adapter, and none runs.
struct NoneRuns<'a>(&'a Host, provision::NoneRuns);

impl provision::create::Runner for NoneRuns<'_> {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        self.0.machine_host()
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        provision::IncusMachines::new(self.1)
    }

    fn ask(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        self.0.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        self.0.run(program, args)
    }
}

impl industry_host::HostRunner for NoneRuns<'_> {
    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        self.0.host()
    }
}

/// A workshop's container that is stopped or not there answers nobody: the
/// doctor says so with the command that brings it up, fails for nothing, and does
/// not end as where all is well. `exit` is what Incus ends a command in it with.
fn doctor_names_the_container_that_is_down(there: bool, exit: i32) {
    let (_r, l, h) = ready();
    let app = "INDUSTRY_ADAPTER_CLIENT_ID=d\nINDUSTRY_ADAPTER_CLIENT_SECRET=e\n";
    h.answer("systemd-creds decrypt", 0, &(with_own_key() + app));
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    let s = with_workshop(&l, env, false);
    let on = NoneRuns(
        &h,
        provision::NoneRuns {
            there,
            reads: true,
            exit,
        },
    );
    let mut said = Vec::new();
    let done = doctor(&on, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    assert_eq!(done, Ok(()), "{said:#?}");
    let line = said
        .iter()
        .find(|t| t.starts_with("nobody answers people: "));
    let line = line.unwrap_or_else(|| panic!("nothing says it: {said:#?}"));
    let command = "this starts it: sudo industry workshop create";
    assert!(line.ends_with(command), "{line}");
    assert_eq!(
        said.last().unwrap(),
        "the check passed, but for what it says of the workshop above"
    );
    let commands = said.iter().filter(|t| t.contains(CREATE)).count();
    assert_eq!(commands, 1, "one line for one state: {said:#?}");
}

const CREATE: &str = "sudo industry workshop create";

/// What a check says of a host without names whose settings have a workshop, in
/// a container that is `presence` and has `files`, the lines that name
/// [`CREATE`] and the last one. `amiss` has the host be otherwise.
fn told_of_the_workshop(
    presence: Presence,
    files: &[(&str, &str)],
    amiss: impl Fn(&Host),
    of_doctor: bool,
    at_work: bool,
) -> (Vec<String>, String) {
    let (_r, l, h) = ready();
    let app = "INDUSTRY_ADAPTER_CLIENT_ID=d\nINDUSTRY_ADAPTER_CLIENT_SECRET=e\n";
    h.answer("systemd-creds decrypt", 0, &(with_own_key() + app));
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    let s = with_workshop(&l, env, false);
    let on = Target::Service(provision::Service::Workshop);
    h.port().machine(&on, presence);
    for (path, text) in files {
        let path = provision::GuestPath::new(path).unwrap();
        h.port().file(&on, &path, text.as_bytes());
    }
    amiss(&h);
    let run = at_work.then(|| service_containers::workshop::alone(&l, "workshop create").unwrap());
    let mut said = Vec::new();
    let mut say = |x: &str| said.push(x.to_owned());
    let done = match of_doctor {
        true => doctor(&h, &l, &s, &mut say),
        false => check_run(&h, &l, &s, &mut say),
    };
    drop(run);
    assert_eq!(done, Ok(()), "{said:#?}");
    let last = said.last().unwrap().clone();
    said.retain(|t| t.contains(CREATE));
    (said, last)
}

/// A `workshop create` that did not end, or was never made whole in the
/// container that runs, is named by the doctor with the command that ends it,
/// and fails nothing. One that is at work is not, nor where the container does
/// not say. The check of `init` and an upgrade says nothing of it.
#[test]
fn the_doctor_names_a_workshop_create_that_did_not_end() {
    const APPLIED: &str = "/var/lib/industry-workshop.applied";
    const BEFORE: &str = "/var/lib/industry-workshop/applied";
    const PASSED: &str = "the check passed";
    const BUT: &str = "the check passed, but for what it says of the workshop above";
    let well = |h: &Host| people_wait(h, 1);
    let silent = |h: &Host| {
        people_wait(h, 1);
        h.port().fail(Op::Read, Times::Always, times_out(Op::Read));
    };
    let up = Presence::Running;
    type Files<'a> = &'a [(&'a str, &'a str)];
    type Case<'a> = (&'a str, Files<'a>, &'a dyn Fn(&Host), bool, bool, bool);
    let cases: [Case; 7] = [
        ("cut", &[], &well, true, false, true),
        ("at work", &[], &well, true, true, false),
        (
            "whole",
            &[(APPLIED, "ab\n"), (BEFORE, "moved\n")],
            &well,
            true,
            false,
            false,
        ),
        (
            "unset",
            &[(APPLIED, "unset\n"), (BEFORE, "moved\n")],
            &well,
            true,
            false,
            false,
        ),
        (
            "an older release's",
            &[(BEFORE, "ab\n")],
            &well,
            true,
            false,
            true,
        ),
        ("no answer", &[], &silent, true, false, false),
        ("the check of init", &[], &well, false, false, false),
    ];
    for (case, files, amiss, of_doctor, at_work, named) in cases {
        let (said, last) = told_of_the_workshop(up, files, amiss, of_doctor, at_work);
        assert_eq!(last, if named { BUT } else { PASSED }, "{case}: {said:#?}");
        assert_eq!(said.len(), usize::from(named), "{case}: {said:#?}");
        for line in &said {
            let starts = "there is no record of a whole run of industry workshop create, ";
            assert!(line.starts_with(starts), "{case}: {line}");
            assert!(
                line.ends_with(&format!("If none runs now, this makes one: {CREATE}")),
                "{line}"
            );
        }
    }
}

/// While the two checkouts of the settings are at different commits a run leaves
/// no record, so the doctor names the pull before it.
#[test]
fn the_doctor_names_the_settings_pull_where_the_checkouts_are_apart() {
    for (theirs, apart) in [("abcd\n", true), ("0123\n", false)] {
        let amiss = |h: &Host| {
            people_wait(h, 1);
            h.answer_containing("rev-parse HEAD", 0, "0123\n");
            let theirs = theirs.to_owned();
            h.port().guest(move |_, run, _, _| {
                let head = run
                    .cmd
                    .args()
                    .ends_with(&["rev-parse".into(), "HEAD".into()]);
                head.then(|| provision::Ran {
                    ended: provision::Ended::Exit(0),
                    stdout: theirs.clone().into(),
                    said: String::new(),
                })
            });
        };
        let (said, _) = told_of_the_workshop(Presence::Running, &[], amiss, true, false);
        let [line] = said.as_slice() else {
            panic!("{said:#?}");
        };
        let pull = format!("if none runs now: sudo systemctl start industry-pull && {CREATE}");
        assert_eq!(line.ends_with(&pull), apart, "{line}");
        assert_eq!(
            line.contains("at another commit than the host's"),
            apart,
            "{line}"
        );
    }
}

/// Where another line names the command already, the missing record is not said
/// as well.
#[test]
fn the_doctor_names_a_cut_create_once() {
    let waits = |h: &Host| people_wait(h, 0);
    let down = |h: &Host| {
        people_wait(h, 1);
        let ask = [
            "systemctl",
            "is-active",
            "--quiet",
            "industry-workshop.service",
        ];
        answers_with(h, &ask, 3);
        answers_with(h, &["test", "-e", "/var/lib/industry-workshop.applied"], 1);
    };
    type Amiss<'a> = &'a dyn Fn(&Host);
    let cases: [(Amiss, &str); 2] = [
        (&waits, "people's requests wait: "),
        (&down, "nobody answers people: "),
    ];
    for (amiss, starts) in cases {
        let (said, _) = told_of_the_workshop(Presence::Running, &[], amiss, true, false);
        let [line] = said.as_slice() else {
            panic!("{starts}{said:#?}");
        };
        assert!(line.starts_with(starts), "{line}");
    }
}

/// The container's answer whether people's requests wait: 1 where none do.
fn people_wait(h: &Host, code: i32) {
    let file = "/run/systemd/system/industry-interface.service.d/zzzz-waits.conf";
    answers_with(h, &["test", "-e", file], code);
}

/// `cmd`, asked by root in the workshop's container, ends with `code`.
fn answers_with(h: &Host, cmd: &[&str], code: i32) {
    h.port().answer(
        &Target::Service(provision::Service::Workshop),
        &provision::Who::Root,
        &provision::GuestCommand::new(cmd[0], &cmd[1..]).unwrap(),
        &[provision::Ran {
            ended: provision::Ended::Exit(code),
            stdout: Vec::new(),
            said: String::new(),
        }],
    );
}

#[test]
fn the_doctor_names_a_stopped_workshop_where_incus_ends_with_1() {
    doctor_names_the_container_that_is_down(true, 1);
}

#[test]
fn the_doctor_names_a_stopped_workshop_where_incus_ends_with_255() {
    doctor_names_the_container_that_is_down(true, 255);
}

#[test]
fn the_doctor_names_a_missing_workshop_where_incus_ends_with_1() {
    doctor_names_the_container_that_is_down(false, 1);
}

#[test]
fn the_doctor_names_a_missing_workshop_where_incus_ends_with_255() {
    doctor_names_the_container_that_is_down(false, 255);
}

/// An `init` ends well on a host whose settings have a workshop that was never
/// made: what its check says of it fails nothing.
#[test]
fn an_init_before_the_first_workshop_create_ends_well() {
    let (_r, l, h) = ready();
    let toml = "[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
        model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    add(&l, "industry.toml", toml);
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), env).unwrap();
    let app = "INDUSTRY_ADAPTER_CLIENT_ID=d\nINDUSTRY_ADAPTER_CLIENT_SECRET=e\n";
    h.answer("systemd-creds decrypt", 0, &(with_own_key() + app));
    let mut said = Vec::new();
    let done = run(&h, &l, None, Some(answers()), &mut Never, &mut |x: &str| {
        said.push(x.to_owned());
    });
    assert_eq!(done.unwrap(), Outcome::Done, "{said:#?}");
    let ends = said.iter().any(|x| x.starts_with("the check passed"));
    assert!(ends, "{said:#?}");
}

/// Where the container's state does not read, Incus's refusal of a command in it
/// tells all the same: the check that `init` and an upgrade end with names the
/// command and does not end as where all is well.
fn the_check_goes_by_the_refusal(there: bool, exit: i32) {
    let (_r, l, h) = ready();
    let app = "INDUSTRY_ADAPTER_CLIENT_ID=d\nINDUSTRY_ADAPTER_CLIENT_SECRET=e\n";
    h.answer("systemd-creds decrypt", 0, &(with_own_key() + app));
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    let s = with_workshop(&l, env, false);
    let reads = false;
    let on = NoneRuns(&h, provision::NoneRuns { there, reads, exit });
    let mut said = Vec::new();
    let done = check_run(&on, &l, &s, &mut |x: &str| said.push(x.to_owned()));
    assert_eq!(done, Ok(()), "{said:#?}");
    let line = said.iter().any(|t| {
        t.starts_with("nobody answers people: ")
            && t.ends_with("this starts it: sudo industry workshop create")
    });
    assert!(line, "nothing says it: {said:#?}");
    assert_eq!(
        said.last().unwrap(),
        "the check passed, but for what it says of the workshop above"
    );
}

#[test]
fn the_check_names_a_stopped_workshop_whose_state_does_not_read_with_1() {
    the_check_goes_by_the_refusal(true, 1);
}

#[test]
fn the_check_names_a_stopped_workshop_whose_state_does_not_read_with_255() {
    the_check_goes_by_the_refusal(true, 255);
}

#[test]
fn the_check_names_a_missing_workshop_whose_state_does_not_read_with_1() {
    the_check_goes_by_the_refusal(false, 1);
}

#[test]
fn the_check_names_a_missing_workshop_whose_state_does_not_read_with_255() {
    the_check_goes_by_the_refusal(false, 255);
}
