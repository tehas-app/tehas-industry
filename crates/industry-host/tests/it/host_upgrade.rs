//! `industry upgrade`: manual, signed, refused before any change when it
//! cannot hold, and rolled back when the check fails.

use crate::common;
use crate::sums::{sum_line, sum_line_bytes};

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::Host;
use industry_host::upgrade::{carry_on, container_left, run};
use provision::Reach as Reaches;
use provision::layout::Layout;
use provision::layout::{Answers, save};
use provision::{
    Call, Fault as MachineFault, Op as MachineOp, Presence, Refusal, Said, Service, Target, Times,
};
use tehas_ports::Actor;
use tehas_ports::fake::{CodeHostOp, Fault, Op};

/// The version the upgrade is told this program has: no crate's, so an
/// upgrade that read its own crate's version (0.1.0) or the binary's would
/// fail these tests. industry's host::cli gives it `industry::version()`.
const CURRENT: &str = "1.2.3";

use testing::copy_tree as copy;

pub(crate) fn host() -> (testing::TestDir, Layout, Host) {
    let r = testing::TestDir::new("industry-upgrade");
    let l = Layout::under(&r);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &l.settings(),
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&l.settings(), settings::adapter_cert_set);
    save(
        &l,
        &Answers {
            settings_url: "git@github.com:acme/settings.git".into(),
            settings_dir: None,
            names: None,
        },
    )
    .unwrap();
    work_of_roots(&l);
    let h = Host::default();
    h.answer("uname -m", 0, "x86_64\n");
    h.answer("systemd-creds decrypt", 0, &app_secrets());
    let same = format!("v{CURRENT}");
    for tag in ["v9.0.0", "v0.0.1", "v0.37.0", "v1.0.0", &same] {
        released(&h, tag);
    }
    (r, l, h)
}

/// The upgrade's work folder: the release's download, `new` with what it
/// unpacked, and the skills repositories' copies.
pub(crate) fn work(l: &Layout) -> std::path::PathBuf {
    l.upgrade().join("release")
}

/// The upgrade's work folder, stood up for a run: every folder from the
/// host's root down to it written by its owner alone (the umask of the
/// tests may let the group write), the owner standing in for root. What
/// stands in it the host itself unpacks, through the walk, at 0755 and
/// 0644 of its own, a file at 0755 when its tar header gives it an
/// execute bit.
pub(crate) fn work_of_roots(l: &Layout) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(work(l).join("new")).unwrap();
    let mode = |p: &Path, m: u32| {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    };
    let mut at = l.root.clone();
    mode(&at, 0o755);
    for c in work(l).join("new").strip_prefix(&l.root).unwrap() {
        at.push(c);
        mode(&at, 0o755);
    }
}

/// Make `p` under the host's root with the chain to it written by its
/// owner alone: the state the walk of an earlier run leaves for a law
/// that pre-makes what a later read passes through.
fn make_owned(l: &Layout, p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(p).unwrap();
    let mut at = l.root.clone();
    for c in p.strip_prefix(&l.root).unwrap() {
        at.push(c);
        if at.is_dir() {
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

/// The unpacked state the walk leaves in `new` for `tag`, stood by hand
/// for a law that runs the second half alone through [`carry_on`]: each
/// member of [`release_members`] at its own name, directories 0755 and
/// files at their mode, as the host's own walk writes them.
pub(crate) fn stand_unpack(l: &Layout, tag: &str) {
    use std::os::unix::fs::PermissionsExt;
    for (name, bytes, mode) in release_members(tag) {
        let at = work(l).join("new").join(&name);
        make_owned(l, at.parent().unwrap());
        std::fs::write(&at, &bytes).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

/// The release `tag` on the fake object storage, carrying the files for
/// x86_64: the tarball of [`release_package`], its `.sha256` as
/// `sha256sum` writes it, and its signature.
fn released(h: &Host, tag: &str) {
    release_package_bytes(h, tag, &release_package(tag));
}

/// The release `tag` carrying `tarball` as its tarball, with the `.sha256`
/// that holds it and a signature.
pub(crate) fn release_package_bytes(h: &Host, tag: &str, tarball: &[u8]) {
    let [tar, sha, sig] = provision::layout::files(tag, "x86_64");
    h.2.put(&format!("{tag}/{tar}"), tarball);
    h.2.put(
        &format!("{tag}/{sha}"),
        sum_line_bytes(&tar, tarball).as_bytes(),
    );
    h.2.put(&format!("{tag}/{sig}"), b"a signature");
}

/// The members [`release_package`] carries for `tag`: the host's programs
/// and the release's millwright skill, of the flat shape or the one-top-
/// folder shape the tag's shape is.
pub(crate) fn release_members(tag: &str) -> Vec<(String, Vec<u8>, u32)> {
    let top = provision::layout::release_is_new(tag).then(|| provision::layout::top_folder(tag));
    let at = |n: &str| match &top {
        Some(t) => format!("{t}/bin/{n}"),
        None => n.to_owned(),
    };
    let skills = match &top {
        Some(t) => format!("{t}/skills/millwright/SKILL.md"),
        None => "skills/millwright/SKILL.md".to_owned(),
    };
    let mut members: Vec<(String, Vec<u8>, u32)> = industry_host::host_programs()
        .unwrap()
        .into_iter()
        .map(|p| (at(p), b"the release's program".to_vec(), 0o755))
        .collect();
    members.push((skills, b"# millwright".to_vec(), 0o644));
    members
}

/// `tag`'s release tarball as bytes, of its shape: [common::release_tar]
/// of [`release_members`].
pub(crate) fn release_package(tag: &str) -> Vec<u8> {
    let made = release_members(tag);
    let members: Vec<(&str, &[u8], u32)> = made
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    common::release_tar(&members)
}

/// The files of `tag`'s release for x86_64 the upgrade downloaded.
fn downloads(l: &Layout, tag: &str) -> Vec<String> {
    let work = work(l);
    provision::layout::files(tag, "x86_64")
        .into_iter()
        .filter(|f| work.join(f).is_file())
        .collect()
}

pub(crate) fn signed(_: &Path, _: &str, _: &str) -> Result<(), String> {
    Ok(())
}

/// A good upgrade of the host.
pub(crate) fn upgraded(h: &Host, l: &Layout) -> Result<(), String> {
    run(h, l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet())
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

/// The 1.x concierge's container, by its name.
fn concierge() -> Target {
    Target::of("concierge").unwrap()
}

#[test]
fn a_container_named_concierge_refuses_the_upgrade() {
    let h = Host::default();
    // There in any state, stopped too, it refuses; gone, it does not.
    h.port().machine(&concierge(), Presence::Stopped);
    let e = container_left(&h)
        .unwrap()
        .unwrap_or_else(|| panic!("refused"));
    assert!(
        e.starts_with("the container concierge, the 1.x concierge's, is still on this host: "),
        "{e}"
    );
    assert!(e.contains("stop and delete it first"), "{e}");
    assert!(
        e.ends_with("as docs/upgrade-2.0.md says; nothing was changed"),
        "{e}"
    );
    h.port().machine(&concierge(), Presence::Missing);
    assert_eq!(container_left(&h).unwrap(), None);
    // The strict presence read each time, and nothing else: not the
    // state, which reads any "not found" as gone.
    assert_eq!(
        h.port().calls(),
        vec![Call::Exists(concierge()), Call::Exists(concierge())]
    );
}

#[test]
fn a_concierge_check_that_cannot_answer_refuses_the_upgrade() {
    // A host whose machine tools cannot be reached is not a host without
    // the container: the check failed to answer, and the upgrade is refused.
    let h = Host::default();
    h.port().unreachable();
    assert_eq!(
        container_left(&h).unwrap_err(),
        "cannot tell whether the container concierge is on this host: \
         cannot reach the machine host; nothing was changed"
    );
    // Nor is a read the host refused, with the container not there.
    let h = Host::default();
    h.port().fail(
        MachineOp::State,
        Times::Always,
        MachineFault::Refused(Refusal::Invalid, Said::new("the list exited 1: failed")),
    );
    assert_eq!(
        container_left(&h).unwrap_err(),
        "cannot tell whether the container concierge is on this host: \
         the list exited 1: failed; nothing was changed"
    );
}

#[test]
fn a_prerelease_of_another_shape_is_refused() {
    for tag in [
        "v1.0.0-beta",
        "v1.0.0-beta.",
        "v1.0.0-beta.x",
        "v1.0.0-beta1",
        "v1.0.0-dev.1",
        "v1.0.0-rc.1.1",
        "v1.0.0+build",
        "v1.0",
    ] {
        let (_r, l, h) = host();
        let e = run(&h, &l, CURRENT, Some(tag), true, signed, &mut quiet()).unwrap_err();
        assert!(e.contains("vX.Y.Z-beta.N"), "{tag}: {e}");
        assert!(downloads(&l, tag).is_empty(), "{tag}");
    }
}

#[test]
fn an_upgrade_reads_a_beta_tag() {
    let (_r, l, h) = host();
    let e = run(
        &h,
        &l,
        CURRENT,
        Some("v0.0.1-beta.1"),
        false,
        signed,
        &mut quiet(),
    )
    .unwrap_err();
    assert!(e.contains("not newer"), "{e}");
}

#[test]
fn downgrade_needs_force() {
    let (_r, l, h) = host();
    let e = run(&h, &l, CURRENT, Some("v0.0.1"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("--force"), "{e}");
    assert!(downloads(&l, "v0.0.1").is_empty());
}

/// The release is compared with the version the caller gives, not one the
/// host's code reads itself.
#[test]
fn the_release_is_compared_with_the_given_version() {
    let (_r, l, h) = host();
    let e = run(&h, &l, "9.8.7", Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("v9.0.0 is not newer than this program's v9.8.7"),
        "{e}"
    );
    assert!(downloads(&l, "v9.0.0").is_empty());
}

#[test]
fn the_same_release_needs_force_and_no_rollback_note() {
    let (_r, l, h) = host();
    let same = format!("v{CURRENT}");
    let e = run(&h, &l, CURRENT, Some(&same), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("--force"), "{e}");
    assert!(!e.contains("roll back"), "{e}");
}

#[test]
fn a_forced_downgrade_below_the_oldest_release_is_refused_before_any_download() {
    // Industry 2.0 upgrades from 1.0.x only, and goes back no further.
    for tag in ["v0.0.1", "v0.37.0"] {
        let (_r, l, h) = host();
        let e = run(&h, &l, CURRENT, Some(tag), true, signed, &mut quiet()).unwrap_err();
        assert!(e.contains("older than v1.0.0"), "{tag}: {e}");
        assert!(e.contains("nothing was changed"), "{tag}: {e}");
        assert!(downloads(&l, tag).is_empty(), "{tag}");
    }
}

#[test]
fn a_forced_downgrade_to_the_oldest_release_goes_ahead() {
    let (_r, l, h) = host();
    run(&h, &l, CURRENT, Some("v1.0.0"), true, signed, &mut quiet()).unwrap();
    assert!(!downloads(&l, "v1.0.0").is_empty());
}

#[test]
fn the_newest_release_is_asked_for_when_none_is_given() {
    let (_r, l, h) = host();
    h.2.put("latest", b"v0.0.1\n");
    let e = run(&h, &l, CURRENT, None, false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("v0.0.1"), "{e}");
    assert_eq!(
        h.2.asked(),
        [format!("{}/latest", common::DOWNLOADS)],
        "the newest release is read from latest, with no credential"
    );
    assert_eq!(h.1.sent(), 0, "{:?}", h.1.reaches());
}

#[test]
fn a_latest_that_names_no_stable_tag_stops_before_any_download() {
    for body in [
        "",
        "v9.0.0-rc.1\n",
        "v9.0.0\nv9.1.0\n",
        "9.0.0\n",
        "../v9.0.0\n",
    ] {
        let (_r, l, h) = host();
        h.2.put("latest", body.as_bytes());
        let e = run(&h, &l, CURRENT, None, false, signed, &mut quiet()).unwrap_err();
        assert!(
            e.starts_with("the newest release: latest names"),
            "{body:?}: {e}"
        );
        assert_eq!(h.2.asked().len(), 1, "{body:?}");
    }
    let (_r, l, h) = host();
    let e = run(&h, &l, CURRENT, None, false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("/latest: missing or refused"), "{e}");
}

#[test]
fn settings_the_new_release_refuses_stop_before_any_change() {
    let (_r, l, h) = host();
    h.answer_containing("settings check", 78, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("settings"), "{e}");
    assert!(
        !h.calls.borrow().iter().any(|c| c.contains(".prev")),
        "{:#?}",
        h.calls.borrow()
    );
}

/// The refusal says why: each line the new release's check printed, such as
/// a factory whose tehas is below the lowest the new release manages.
#[test]
fn the_new_releases_refusal_says_each_reason() {
    let (_r, l, h) = host();
    let why = "factories/a/factory.toml: factory a's tehas v1.0.1 is below the lowest \
               industry 2.0 manages, v2.0.0-alpha.1";
    h.answer_containing("settings check", 78, why);
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(e.contains(why), "{e}");
}

/// A host whose settings still hold 2.0's `[obeya]`, and whose check
/// refuses anyway (#2263): the upgrade says the check's sentences,
/// changes nothing, and swaps no program. The sentence the fake check
/// answers is this release's own load of the checkout, the refusal the
/// check makes of every tree, the upgrade's own copy among them.
#[test]
fn settings_with_the_2_0_obeya_section_stop_the_upgrade_with_nothing_changed() {
    let (_r, l, h) = host();
    let toml = l.settings().join("industry.toml");
    let text = format!(
        "{}\n[obeya]\nlisten = \"0.0.0.0:8493\"\nurl = \"http://obeya.tehas\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
        std::fs::read_to_string(&toml).unwrap()
    );
    std::fs::write(&toml, &text).unwrap();
    let why = settings::load(&l.settings()).unwrap_err().to_string();
    assert_eq!(
        why,
        "industry.toml: [obeya] is not read since 2.1: write it as [annex.obeya]; \
         a host on 2.0 takes Obeya out before the upgrade, and where people use \
         Obeya takes the guide's steps 1 to 5 in one go, pinning Obeya v2.0.0 or later \
         (deploy/README.md, \"Obeya from 2.0\")"
    );
    h.answer_containing("settings check", 78, &why);
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("refuses the settings"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(e.contains(&why), "{e}");
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), text);
    assert!(
        !h.calls.borrow().iter().any(|c| c.contains(".prev")),
        "{:#?}",
        h.calls.borrow()
    );
}

/// A host whose settings hold neither of 2.0's names, the form the
/// guide's step 1 leaves (deploy/README.md, "Obeya from 2.0"), and
/// industry's secrets still hold 2.0's Obeya key. The upgrade
/// goes through to the new release's units, nothing refuses or says the
/// key, and the secrets are not written: the key stays as it is, as the
/// guide's step 3 says. The settings are the guide's own state, the tree
/// the gate also holds to the released 2.0 program.
#[test]
fn settings_with_obeya_taken_out_upgrade_with_the_2_0_key_left() {
    let (_r, l, h) = host();
    std::fs::remove_dir_all(l.settings().join("factories")).unwrap();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/obeya-from-2.0/out"),
        &l.settings(),
    );
    let loaded = settings::load(&l.settings()).unwrap_or_else(|p| panic!("{p}"));
    assert!(!loaded.obeya_on());
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_OBEYA_KEY=k\n{}", app_secrets()),
    );
    h.answer_containing("settings check", 0, "");
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    let bin = l.bin().display().to_string();
    assert!(h.ran(&format!("{bin}/industry init --units-only")));
    assert!(
        !said.iter().any(|s| s.contains("OBEYA")),
        "nothing says the key: {said:#?}"
    );
    assert!(
        !h.ran("systemd-creds encrypt"),
        "the secrets are not written: {:#?}",
        h.calls.borrow()
    );
}

/// What the new release's check notes and passes, such as a plugin whose
/// repository gave no answer, is said by the upgrade (#3232).
#[test]
fn an_upgrade_says_the_notes_of_the_check_that_passed() {
    let (_r, l, h) = host();
    h.answer_containing("settings check", 0, "industry: plugin notes: it stands\n");
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    assert!(
        said.iter().any(|s| s == "plugin notes: it stands"),
        "{said:#?}"
    );
}

/// A host that runs Obeya on 2.0, with the names 2.0 writes, upgraded by
/// this release's own program: nothing takes the names out. This
/// release's load of its copy refuses them and says so, the new release's
/// check refuses them with the load's sentences, one per name and file,
/// each naming the deploy guide's section, and the upgrade stops there:
/// the checkout is byte for byte as it was, no program is swapped, no unit
/// is touched and the secrets are not written.
#[test]
fn a_host_running_obeya_on_2_0_is_refused_with_nothing_changed() {
    let (_r, l, h) = host();
    std::fs::remove_dir_all(l.settings().join("factories")).unwrap();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/obeya-from-2.0/on-2.0"),
        &l.settings(),
    );
    let files = [
        "industry.toml",
        "factories/acme-api/factory.toml",
        "factories/acme-web/factory.toml",
    ];
    let bytes = || -> Vec<Vec<u8>> {
        files
            .iter()
            .map(|f| std::fs::read(l.settings().join(f)).unwrap())
            .collect()
    };
    let before = bytes();
    let why = settings::load(&l.settings()).unwrap_err().to_string();
    let lines: Vec<&str> = why.lines().collect();
    assert_eq!(lines.len(), 3, "{why}");
    for (line, start) in lines.iter().zip([
        "industry.toml: [obeya] is not read since 2.1",
        "industry.toml: [workshop] obeya is not read since 2.1",
        "factories/acme-api/factory.toml: [workshop] obeya is not read since 2.1",
    ]) {
        assert!(line.starts_with(start), "{line}");
        assert!(
            line.ends_with("(deploy/README.md, \"Obeya from 2.0\")"),
            "{line}"
        );
    }
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_OBEYA_KEY=k\n{}", app_secrets()),
    );
    h.answer_containing("settings check", 78, &why);
    let (done, said) = said_by(&h, &l, "v9.0.0");
    let e = done.unwrap_err();
    assert!(e.contains("refuses the settings"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    for line in &lines {
        assert!(e.contains(line), "{line}: {e}");
    }
    assert!(
        said.iter()
            .any(|s| s.starts_with("this release cannot read the settings")),
        "{said:#?}"
    );
    assert!(
        !said.iter().any(|s| s.starts_with("settings rewritten")),
        "{said:#?}"
    );
    assert_eq!(bytes(), before, "the checkout is as it was");
    let bin = l.bin().display().to_string();
    for c in h.calls.borrow().iter() {
        assert!(!c.contains(".prev"), "{c}");
        assert!(!c.contains(&format!("{bin}/industry init")), "{c}");
        assert!(!c.contains("systemd-creds encrypt"), "{c}");
        let asks = c.starts_with("systemctl is-");
        assert!(asks || !c.contains("systemctl"), "{c}");
    }
}

#[test]
fn a_good_upgrade_keeps_prev_and_rewrites_the_units() {
    let (_r, l, h) = host();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let bin = l.bin().display().to_string();
    assert!(h.ran(&format!("cp -p {bin}/industry {bin}/industry.prev")));
    assert!(h.ran(&format!("{bin}/industry init --units-only")));
    assert!(h.ran("systemctl try-restart industry-gateway.service"));
    assert!(
        !h.ran(&format!("install -m 0755 {bin}/industry.prev")),
        "no rollback"
    );
}

/// A host from a release before the disk guard's timer: `init --units-only`
/// writes its unit, and nothing has enabled or started it.
fn without_disk_timer(h: &Host) {
    let on = "systemctl enable --now industry-disk.timer";
    h.until(
        on,
        "systemctl is-enabled --quiet industry-disk.timer",
        1,
        "",
    );
    h.until(on, "systemctl is-active --quiet industry-disk.timer", 3, "");
}

#[test]
fn an_upgrade_enables_a_unit_the_release_adds() {
    let (_r, l, h) = host();
    without_disk_timer(&h);
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let bin = l.bin().display().to_string();
    let calls = h.calls.borrow();
    let at = |line: &str| calls.iter().position(|c| c == line).expect(line);
    assert!(
        at(&format!("{bin}/industry init --units-only"))
            < at("systemctl enable --now industry-disk.timer")
    );
    assert!(!calls.contains(&"systemctl try-restart industry-disk.timer".to_owned()));
    assert!(calls.contains(&"systemctl try-restart industry-loop.service".to_owned()));
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("systemctl enable --now industry-loop")),
        "an enabled unit is only restarted"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with(&format!("install -m 0755 {bin}/industry.prev"))),
        "no rollback"
    );
    drop(calls);
}

/// A timer that is enabled and stands still is found before anything is
/// fetched or changed, on the way to a release and on the way back, and by the
/// new release's own program where that one finishes the upgrade. It is named
/// with the command that starts it, and no upgrade starts it.
#[test]
fn an_upgrade_stops_at_a_timer_that_stands_still_and_changes_nothing() {
    let stops = |h: &Host, l: &Layout, timers: &str, go: &mut dyn FnMut() -> Result<(), String>| {
        let before = all_of(&l.settings());
        let e = go().unwrap_err();
        assert_eq!(
            e,
            format!(
                "enabled and not running: {}. The check at the end of an upgrade fails on that. \
                 Start it with sudo systemctl start {timers}, then run the upgrade again; \
                 nothing was changed",
                timers.replace(' ', ", ")
            )
        );
        assert!(
            all_of(&l.settings()) == before && !l.bin().exists(),
            "{timers}"
        );
        assert!(h.2.asked().is_empty(), "nothing is downloaded");
        let calls = h.calls.borrow();
        for change in ["start", "enable", "try-restart", "disable"] {
            let change = format!("systemctl {change} ");
            assert!(!calls.iter().any(|c| c.starts_with(&change)), "{calls:#?}");
        }
        assert!(!calls.iter().any(|c| c.contains("--units-only")));
    };
    let still = |h: &Host, timers: &str| {
        for timer in timers.split(' ') {
            h.answer(&format!("systemctl is-active --quiet {timer}"), 3, "");
        }
    };
    let both = "industry-pull.timer industry-disk.timer";
    for timers in ["industry-pull.timer", "industry-disk.timer", both] {
        for (tag, force) in [("v9.0.0", false), ("v1.0.0", true)] {
            let (_r, l, h) = host();
            still(&h, timers);
            stops(&h, &l, timers, &mut || {
                run(&h, &l, CURRENT, Some(tag), force, signed, &mut quiet())
            });
        }
        let (_r, l, h) = host();
        stand_unpack(&l, "v9.0.0");
        still(&h, timers);
        stops(&h, &l, timers, &mut || {
            carry_on(&h, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut quiet())
        });
    }
    // Settings that only the new release reads name no fewer of them.
    let (_r, l, h) = host();
    with_an_unknown_table(&l);
    still(&h, "industry-pull.timer");
    stops(&h, &l, "industry-pull.timer", &mut || {
        run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet())
    });
}

#[test]
fn a_rollback_turns_off_the_unit_the_release_turned_on() {
    let (_r, l, h) = host();
    without_disk_timer(&h);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("industry-loop.service"), "{e}");
    let bin = l.bin().display().to_string();
    let calls = h.calls.borrow();
    let at = |line: &str| calls.iter().position(|c| c == line).expect(line);
    let back = at(&format!(
        "install -m 0755 {bin}/industry.prev {bin}/industry.new"
    ));
    let off = at("systemctl disable --now industry-disk.timer");
    assert!(at("systemctl enable --now industry-disk.timer") < back);
    assert!(back < off, "{calls:#?}");
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.starts_with("systemctl enable --now"))
            .count(),
        1,
        "the rollback turns nothing on"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("systemctl disable --now industry-loop")),
        "a unit that was enabled stays so"
    );
    drop(calls);
}

#[test]
fn failed_check_rolls_back() {
    let (_r, l, h) = host();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("industry-loop.service"), "{e}");
    let bin = l.bin().display().to_string();
    let calls = h.calls.borrow();
    let back = calls
        .iter()
        .position(|c| c == &format!("install -m 0755 {bin}/industry.prev {bin}/industry.new"))
        .expect("the program put back");
    let units = calls
        .iter()
        .rposition(|c| c == &format!("{bin}/industry init --units-only"))
        .unwrap();
    assert!(back < units, "the old program writes its own units back");
    drop(calls);
}

/// The check at the end of an upgrade says nothing of the `tehas` command of a
/// release that is not the checking program's, on the way to a release and on
/// the way back. Where its own release is in place it does: put in again, put
/// back by a rollback, or upgraded to by the program that finishes it.
#[test]
fn an_upgrade_holds_the_tehas_command_to_no_pin_but_that_of_the_release_in_place() {
    let own = format!("v{CURRENT}");
    let another = |l: &Layout| {
        std::fs::create_dir_all(l.bin()).unwrap();
        let front = provision::layout::tehas_front("v9.9.8");
        let to = Path::new("../lib/industry").join(front);
        std::os::unix::fs::symlink(to, l.bin().join("tehas")).unwrap();
    };
    let of_it = |said: &[String]| {
        let line = |s: &&String| s.contains("is not the front of tehas");
        said.iter().filter(line).count()
    };
    for (tag, passes, lines) in [
        ("v9.0.0", true, 0),
        ("v1.0.0", true, 0),
        (own.as_str(), true, 1),
        ("v9.0.0", false, 1),
    ] {
        let (_r, l, h) = host();
        another(&l);
        if !passes {
            let back = format!("install -m 0755 {}/industry.prev", l.bin().display());
            h.until(
                &back,
                "systemctl is-active --quiet industry-loop.service",
                3,
                "",
            );
        }
        let mut said = Vec::new();
        let mut say = |s: &str| said.push(s.to_owned());
        let done = run(&h, &l, CURRENT, Some(tag), true, signed, &mut say);
        assert_eq!(done.is_ok(), passes, "{tag}: {done:?}");
        assert_eq!(of_it(&said), lines, "{tag}, {passes}: {said:#?}");
        assert!(said.iter().any(|s| s == "the check passed"), "{said:#?}");
    }
    // A command that is not industry's is told whichever release is in place.
    let (_r, l, h) = host();
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("tehas"), "a person's").unwrap();
    let mut said = Vec::new();
    let mut say = |s: &str| said.push(s.to_owned());
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut say).unwrap();
    let theirs = |s: &String| s.ends_with("is a tehas of its own, not industry's");
    assert!(said.iter().any(theirs), "{said:#?}");

    let (_r, l, h) = host();
    another(&l);
    stand_unpack(&l, "v9.0.0");
    let mut said = Vec::new();
    let mut say = |s: &str| said.push(s.to_owned());
    carry_on(&h, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut say).unwrap();
    assert_eq!(of_it(&said), 1, "{said:#?}");
}

#[test]
fn a_rollback_whose_units_do_not_come_back_says_so() {
    let (_r, l, h) = host();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (first, rest) = e.split_once('\n').expect(&e);
    assert!(first.contains("industry-loop.service"), "{e}");
    assert!(
        rest.contains("is back in place, but its units did not come back"),
        "{e}"
    );
    assert!(
        rest.contains("industry-loop.service"),
        "the second check's lines: {e}"
    );
    assert!(e.ends_with("run industry doctor"), "{e}");
}

#[test]
fn a_clean_rollback_gives_only_the_first_failure() {
    let (_r, l, h) = host();
    let bin = l.bin().display().to_string();
    h.until(
        &format!("install -m 0755 {bin}/industry.prev"),
        "systemctl is-active --quiet industry-loop.service",
        3,
        "",
    );
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        "industry-loop.service is not running (journalctl -u industry-loop.service)"
    );
}

/// Industry's release is downloaded from object storage with no
/// credential (#1824): no code host site is made for it, and nothing is
/// asked of GitHub.
#[test]
fn the_release_is_downloaded_with_no_credential() {
    let (_r, l, h) = host();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(
        h.1.reaches()
            .iter()
            .all(|(repo, _)| repo != "tehas-app/tehas-industry"),
        "{:?}",
        h.1.reaches()
    );
    assert!(!h.calls.borrow().iter().any(|c| c.starts_with("gh ")));
    let want: Vec<String> = provision::layout::files("v9.0.0", "x86_64")
        .iter()
        .map(|f| format!("{}/v9.0.0/{f}", common::DOWNLOADS))
        .collect();
    assert_eq!(h.2.asked(), want);
    let work = work(&l);
    let [tarball, sha, sig] = provision::layout::files("v9.0.0", "x86_64");
    assert_eq!(
        std::fs::read(work.join(&tarball)).unwrap(),
        release_package("v9.0.0")
    );
    assert_eq!(
        std::fs::read_to_string(work.join(&sha)).unwrap(),
        sum_line_bytes(&tarball, &release_package("v9.0.0"))
    );
    assert_eq!(
        std::fs::read_to_string(work.join(&sig)).unwrap(),
        "a signature"
    );
}

/// What a release whose `.sha256` holds `sum` stops with, and that it
/// stops before the signature is checked or anything is unpacked.
fn refused_for_its_sum(sum: impl Fn(&str) -> String) -> String {
    let (_r, l, h) = host();
    let [tarball, sha, sig] = provision::layout::files("v9.1.0", "x86_64");
    h.2.put(&format!("v9.1.0/{tarball}"), &release_package("v9.1.0"));
    h.2.put(&format!("v9.1.0/{sha}"), sum(&tarball).as_bytes());
    h.2.put(&format!("v9.1.0/{sig}"), b"a signature");
    let verified = std::cell::Cell::new(false);
    let verify = |_: &Path, _: &str, _: &str| {
        verified.set(true);
        Ok(())
    };
    let e = run(&h, &l, CURRENT, Some("v9.1.0"), false, verify, &mut quiet()).unwrap_err();
    assert!(!verified.get(), "the signature was checked: {e}");
    assert!(
        std::fs::read_dir(work(&l).join("new"))
            .unwrap()
            .next()
            .is_none(),
        "the release was unpacked: {e}"
    );
    assert!(!h.ran("install -m 0755"), "{e}");
    e
}

#[test]
fn a_tarball_whose_sum_is_not_its_own_stops_before_any_install() {
    let e = refused_for_its_sum(|tarball| sum_line(tarball, "another file"));
    let [tarball, _, _] = provision::layout::files("v9.1.0", "x86_64");
    assert_eq!(
        e,
        format!(
            "download v9.1.0 for x86_64: {tarball}: its SHA-256 is not the one \
             {tarball}.sha256 names"
        )
    );
}

#[test]
fn a_sum_that_is_not_sha256sums_line_stops_before_any_install() {
    let [tarball, _, _] = provision::layout::files("v9.1.0", "x86_64");
    let want = format!(
        "download v9.1.0 for x86_64: {tarball}.sha256 is not the line sha256sum writes for \
         {tarball}"
    );
    let good = sum_line_bytes(&tarball, &release_package("v9.1.0"));
    let hex = good[..64].to_owned();
    for bad in [
        String::new(),
        format!("{hex}\n"),
        format!("{hex}  other.tar.gz\n"),
        format!("{}  {tarball}\n", hex.to_uppercase()),
        format!("{good}{good}"),
    ] {
        let e = refused_for_its_sum(|_| bad.clone());
        assert!(e.starts_with(&want), "{bad:?}: {e}");
    }
}

#[test]
fn a_release_missing_a_file_stops_before_any_change() {
    let (_r, l, h) = host();
    let files = provision::layout::files("v9.1.0", "x86_64");
    h.2.release("v9.1.0", &[(files[0].as_str(), "a file")]);
    let e = run(&h, &l, CURRENT, Some("v9.1.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains(&format!("the release v9.1.0 has no {}", files[1])),
        "{e}"
    );
    assert!(downloads(&l, "v9.1.0").is_empty());
    assert!(
        std::fs::read_dir(work(&l).join("new"))
            .unwrap()
            .next()
            .is_none(),
        "the release was unpacked"
    );
}

#[test]
fn a_swap_that_fails_halfway_puts_the_first_program_back() {
    let (_r, l, h) = host();
    let bin = l.bin().display().to_string();
    let progs = programs_folder(&l, "v9.0.0");
    h.answer_containing(&format!("install -m 0755 {progs}/industry-gateway "), 1, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("industry-gateway"), "{e}");
    assert!(
        h.ran(&format!(
            "install -m 0755 {bin}/industry.prev {bin}/industry.new"
        )),
        "{:#?}",
        h.calls.borrow()
    );
}

/// The shared secrets, naming industry's own app.
fn app_secrets() -> String {
    use base64::Engine;
    let key = include_str!("../../fixtures/test-app-key.pem");
    format!(
        "INDUSTRY_GITHUB_APP_KEY={}\n",
        base64::engine::general_purpose::STANDARD.encode(key)
    )
}

#[test]
fn a_user_token_stops_the_upgrade_before_any_command() {
    let (_r, l, h) = host();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("{}GH_TOKEN=ghp_x\n", app_secrets()),
    );
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("GH_TOKEN is refused"), "{e}");
    assert!(h.1.sent() == 0 && !h.ran("gh "), "{:?}", h.1.reaches());
}

/// A host whose app key stands under the workshop's 1.x name alone: the
/// rewrite would unset the only copy, so the upgrade stops first, names the
/// name to set and never a value, and leaves the settings and every layer.
/// With the key under a name this release reads, in either spelling, the old
/// one goes.
#[test]
fn the_only_copy_of_the_app_key_is_never_unset() {
    let (_r, l, h) = host();
    let env = l.settings().join("factories/acme-web/instance.env");
    with_an_old_millwright_name(&l);
    let before = std::fs::read_to_string(&env).unwrap();
    for successor in ["", "INDUSTRY_ADAPTER_APP_KEY=\n"] {
        h.answer(
            "systemd-creds decrypt",
            0,
            &format!("INDUSTRY_WORKSHOP_APP_KEY=only-copy\n{successor}"),
        );
        let (done, said) = said_by(&h, &l, "v9.0.0");
        let e = done.unwrap_err();
        assert!(
            e.contains("sudo industry secrets set INDUSTRY_ADAPTER_APP_KEY")
                && e.ends_with("nothing was changed"),
            "{e}"
        );
        assert!(
            !e.contains("only-copy") && !said.iter().any(|s| s.contains("only-copy")),
            "the value was said"
        );
        assert!(!h.ran("systemd-creds encrypt"), "a layer was written");
        assert!(
            !said.iter().any(|s| s.contains("delete it with rm")),
            "a person was told to delete a copy: {said:#?}"
        );
        assert_eq!(h.1.sent(), 0, "{:?}", h.1.reaches());
        assert_eq!(std::fs::read_to_string(&env).unwrap(), before);
    }
    for read in ["INDUSTRY_GITHUB_APP_KEY", "INDUSTRY_ADAPTER_APP_KEY"] {
        let (_r, l, h) = host();
        let key = app_secrets().replace("INDUSTRY_GITHUB_APP_KEY", read);
        h.answer(
            "systemd-creds decrypt",
            0,
            &format!("INDUSTRY_WORKSHOP_APP_KEY=old\n{key}"),
        );
        let (done, said) = said_by(&h, &l, "v9.0.0");
        done.unwrap();
        assert!(
            said.iter()
                .any(|s| s == "INDUSTRY_WORKSHOP_APP_KEY removed from industry.env"),
            "{read}: {said:#?}"
        );
        // The command the refusals above were held not to have run.
        assert!(h.ran("systemd-creds encrypt"));
    }
}

/// The same question where the new release goes on with an upgrade the old
/// one began: it makes the same rewrite.
#[test]
fn an_upgrade_that_goes_on_never_unsets_the_only_copy_either() {
    let (_r, l, h) = host();
    stand_unpack(&l, "v9.0.0");
    h.answer(
        "systemd-creds decrypt",
        0,
        "INDUSTRY_WORKSHOP_APP_KEY=only-copy\n",
    );
    let e = carry_on(&h, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut quiet()).unwrap_err();
    assert!(
        e.contains("sudo industry secrets set INDUSTRY_ADAPTER_APP_KEY")
            && e.ends_with("nothing was changed")
            && !e.contains("only-copy"),
        "{e}"
    );
    assert!(!h.ran("systemd-creds encrypt"), "a layer was written");
}

/// This program as a 2.2 release, for the laws of the way back.
const RUNNING_2_2: &str = "2.2.0-beta.4";
/// A release that reads the app's secrets under their old names alone.
const OLD_NAMES_ONLY: &str = "v2.1.8";
/// The client's id and secret the laws of the way back set.
const CLIENT_ID: &str = "Iv1.wayback-id";
const CLIENT_SECRET: &str = "wayback-secret-1234";

/// The shared secrets with the adapter's app under the new names alone:
/// its key, its client's id and its client's secret.
fn new_names_only() -> String {
    format!(
        "{}INDUSTRY_ADAPTER_CLIENT_ID={CLIENT_ID}\nINDUSTRY_ADAPTER_CLIENT_SECRET={CLIENT_SECRET}\n",
        app_secrets().replace("INDUSTRY_GITHUB_APP_KEY", "INDUSTRY_ADAPTER_APP_KEY")
    )
}

/// The app's key in [`app_secrets`], as the layer holds it.
fn key_value() -> String {
    app_secrets()
        .trim_end()
        .strip_prefix("INDUSTRY_GITHUB_APP_KEY=")
        .unwrap()
        .to_owned()
}

/// The settings of `l` with the app's table under its 2.1 name,
/// which 2.2 reads as well and a release before it alone: the way back to
/// such a release is taken on them (tehas-app/tehas-industry#3180).
fn table_as_two_one_reads_it(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains("\n[adapter]\n"), "{text}");
    std::fs::write(&toml, text.replace("\n[adapter]\n", "\n[github]\n")).unwrap();
}

/// The way back from 2.2 to `tag` with `secrets` as the shared layer: what
/// the run returned and said.
fn back_to(h: &Host, l: &Layout, tag: &str) -> (Result<(), String>, Vec<String>) {
    released(h, tag);
    table_as_two_one_reads_it(l);
    let mut said = Vec::new();
    let done = run(
        h,
        l,
        RUNNING_2_2,
        Some(tag),
        true,
        signed,
        &mut |s: &str| {
            said.push(s.to_owned());
        },
    );
    (done, said)
}

/// No value of the app's is on a command line or in a line said.
fn no_value_shown(h: &Host, said: &[String], e: Option<&str>) {
    for v in [key_value().as_str(), CLIENT_ID, CLIENT_SECRET] {
        assert!(
            !h.calls.borrow().iter().any(|c| c.contains(v)),
            "a value is on a command line"
        );
        assert!(!said.iter().any(|s| s.contains(v)), "a value was said");
        assert!(!e.is_some_and(|e| e.contains(v)), "a value is in the error");
    }
}

/// The way back from 2.2 to a release that reads the old names alone, on a
/// host with the adapter's app under the new names alone: each is written
/// under its old name first, through standard input, before the settings
/// or a program changes, so that release's programs and the workshop's
/// container both find them, and the way back is whole.
#[test]
fn the_way_back_to_the_old_names_writes_them_first() {
    let (_r, l, h) = host();
    h.answer("systemd-creds decrypt", 0, &new_names_only());
    let had = std::rc::Rc::new(std::cell::Cell::new(false));
    let (at, to) = (l.clone(), had.clone());
    h.does("encrypt --name=industry.env", move || {
        to.set(locks_held(&at, "industry.env")[2]);
    });
    let (done, said) = back_to(&h, &l, OLD_NAMES_ONLY);
    done.unwrap();
    assert!(had.get(), "another change could come in between");
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .expect("the shared layer was written");
    let key = key_value();
    for (name, value) in [
        ("INDUSTRY_GITHUB_APP_KEY", key.as_str()),
        ("INDUSTRY_GITHUB_CLIENT_ID", CLIENT_ID),
        ("INDUSTRY_GITHUB_CLIENT_SECRET", CLIENT_SECRET),
        ("INDUSTRY_ADAPTER_APP_KEY", key.as_str()),
        ("INDUSTRY_ADAPTER_CLIENT_ID", CLIENT_ID),
        ("INDUSTRY_ADAPTER_CLIENT_SECRET", CLIENT_SECRET),
    ] {
        assert!(
            settings::envfile::value_of(&written, name).as_deref() == Some(value),
            "{name} not written with its value"
        );
    }
    let calls = h.calls.borrow().clone();
    let at = |starts: &str| calls.iter().position(|c| c.starts_with(starts));
    let bin = l.bin().display().to_string();
    let wrote = at("systemd-creds encrypt --name=industry.env").unwrap();
    let swap = at(&format!("cp -p {bin}/industry {bin}/industry.prev")).expect("the swap");
    assert!(wrote < swap, "{calls:#?}");
    for name in [
        "INDUSTRY_GITHUB_APP_KEY",
        "INDUSTRY_GITHUB_CLIENT_ID",
        "INDUSTRY_GITHUB_CLIENT_SECRET",
    ] {
        assert!(
            said.iter()
                .any(|s| s.starts_with(&format!("{name} set in industry.env"))),
            "{name}: {said:#?}"
        );
    }
    assert!(said.iter().any(|s| s == "upgraded to v2.1.8"), "{said:#?}");
    no_value_shown(&h, &said, None);
}

/// Where the old names cannot be written, the way back stops before any
/// change and names the step a person takes, never a value: no split host.
#[test]
fn the_way_back_stops_with_nothing_changed_when_the_old_names_cannot_be_written() {
    let (_r, l, h) = host();
    h.answer("systemd-creds decrypt", 0, &new_names_only());
    h.answer("systemd-creds encrypt", 1, "");
    let (done, said) = back_to(&h, &l, OLD_NAMES_ONLY);
    let e = done.unwrap_err();
    assert!(
        e.contains("sudo industry secrets set INDUSTRY_GITHUB_APP_KEY")
            && e.contains("standard input")
            && e.contains("nothing was changed"),
        "{e}"
    );
    let bin = l.bin().display().to_string();
    assert!(
        !h.calls.borrow().iter().any(|c| c.contains(&bin)),
        "a program was changed: {:#?}",
        h.calls.borrow()
    );
    assert!(!said.iter().any(|s| s.starts_with("settings rewritten")));
    no_value_shown(&h, &said, Some(&e));
}

/// The secrets change while the way back waits for its turn on them: the old
/// names are written beside what that change wrote.
#[test]
fn the_old_names_are_written_beside_a_change_that_came_first() {
    let (_r, l, h) = host();
    h.answer("systemd-creds decrypt", 0, &new_names_only());
    released(&h, OLD_NAMES_ONLY);
    table_as_two_one_reads_it(&l);
    let at = l
        .names_lock()
        .with_file_name("industry-secrets-industry.env.lock");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let mut held = Some(files::Lock::new().take_as(&at, "industry").unwrap());
    let mut waited = false;
    let (done, _) = files::paused(|| {
        run(
            &h,
            &l,
            RUNNING_2_2,
            Some(OLD_NAMES_ONLY),
            true,
            signed,
            &mut |s: &str| {
                if s.starts_with("waiting for the change at work on industry.env") {
                    waited = true;
                    let theirs = format!("{}THEIRS=t\n", new_names_only());
                    h.answer("systemd-creds decrypt", 0, &theirs);
                    held.take();
                }
            },
        )
    });
    done.unwrap();
    assert!(waited, "the way back did not wait");
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let has = |name| settings::envfile::value_of(&written, name);
    assert_eq!(
        has("THEIRS").as_deref(),
        Some("t"),
        "the other change is lost"
    );
    assert!(has("INDUSTRY_GITHUB_CLIENT_ID").as_deref() == Some(CLIENT_ID));
}

/// An old name that holds another value than the new one is given the new
/// one's, the one 2.2 acts with; one that holds the same is left as it is,
/// and a move to a release that reads the new names writes no old one.
#[test]
fn the_old_names_take_the_value_2_2_acts_with() {
    let (_r, l, h) = host();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!(
            "{}INDUSTRY_GITHUB_CLIENT_ID=an-older-id\nINDUSTRY_GITHUB_CLIENT_SECRET={CLIENT_SECRET}\n",
            new_names_only()
        ),
    );
    let (done, said) = back_to(&h, &l, OLD_NAMES_ONLY);
    done.unwrap();
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    assert!(
        settings::envfile::value_of(&written, "INDUSTRY_GITHUB_CLIENT_ID").as_deref()
            == Some(CLIENT_ID)
            && !written.contains("an-older-id"),
        "the old client id stands"
    );
    assert!(
        said.iter().any(|s| s.starts_with(
            "INDUSTRY_GITHUB_CLIENT_ID replaced in industry.env with the value of \
             INDUSTRY_ADAPTER_CLIENT_ID"
        )),
        "{said:#?}"
    );
    assert!(
        !said
            .iter()
            .any(|s| s.contains("INDUSTRY_GITHUB_CLIENT_SECRET")),
        "{said:#?}"
    );
    no_value_shown(&h, &said, None);

    let (_r, l, h) = host();
    h.answer("systemd-creds decrypt", 0, &new_names_only());
    let (done, _) = back_to(&h, &l, "v2.2.0-alpha.9");
    done.unwrap();
    assert!(!h.ran("systemd-creds encrypt"), "{:#?}", h.calls.borrow());
}

/// A layer that already holds each old name with the value of its new
/// one, as a way back that ran before leaves it: going back again writes
/// no layer and says no name, so a second run of the way back changes
/// nothing.
#[test]
fn a_second_way_back_with_both_names_equal_writes_nothing() {
    let (_r, l, h) = host();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!(
            "{}{}INDUSTRY_GITHUB_CLIENT_ID={CLIENT_ID}\nINDUSTRY_GITHUB_CLIENT_SECRET={CLIENT_SECRET}\n",
            new_names_only(),
            app_secrets()
        ),
    );
    let (done, said) = back_to(&h, &l, OLD_NAMES_ONLY);
    done.unwrap();
    assert!(
        !h.ran("systemd-creds encrypt --name=industry.env"),
        "{:#?}",
        h.calls.borrow()
    );
    assert!(
        !said.iter().any(|s| s.contains("INDUSTRY_GITHUB_")),
        "{said:#?}"
    );
    assert!(said.iter().any(|s| s == "upgraded to v2.1.8"), "{said:#?}");
    no_value_shown(&h, &said, None);
}

/// On the way back to a release that reads the old names alone and the
/// settings this release cannot read, the old names are written before the
/// release's own program is handed the rest: its `--continue` finds them.
#[test]
fn the_way_back_handed_over_writes_the_old_names_before_the_hand_over() {
    let (_r, l, h) = host();
    with_an_unknown_table(&l);
    h.answer("systemd-creds decrypt", 0, &new_names_only());
    h.answer_containing("settings check", 0, "");
    let (done, said) = back_to(&h, &l, OLD_NAMES_ONLY);
    done.unwrap();
    let calls = h.calls.borrow().clone();
    let at = |part: &str| calls.iter().position(|c| c.contains(part));
    let wrote = at("systemd-creds encrypt --name=industry.env").expect("the layer was written");
    let handed = at(&format!(" upgrade --continue v{RUNNING_2_2}")).expect("the hand-over");
    assert!(wrote < handed, "{calls:#?}");
    let written = h
        .input_text("systemd-creds encrypt --name=industry.env")
        .unwrap();
    assert!(
        settings::envfile::value_of(&written, "INDUSTRY_GITHUB_APP_KEY").as_deref()
            == Some(key_value().as_str()),
        "the old key name not written"
    );
    assert!(
        said.iter()
            .any(|s| s.starts_with("INDUSTRY_GITHUB_APP_KEY set in industry.env")),
        "{said:#?}"
    );
    no_value_shown(&h, &said, None);
}

/// The layers the upgrade reads the app's ID from on this host, as 1.0 did:
/// the shared one, industry's own and the factory's.
const ID_LAYERS: [&str; 4] = [
    "industry.env",
    "millwright.env",
    "concierge.env",
    "acme-web.env",
];

/// The rewrite is history: its words, map-skipped, name the era it migrates
/// from, so the expected lines the frozen rewrite says are driven back
/// through the carry table: each carried new name becomes its old one.
fn as_1_x(text: &str) -> String {
    let mut out = text.to_owned();
    for (_, old, new) in settings::carry::CARRY {
        out = out.replace(new, old);
    }
    out
}

/// 1.0.x with `[adapter] app_id` and the old secret holding another value:
/// 1.0 acted as the setting, so it stays, and each layer says what it held
/// as the secret is unset.
#[test]
fn both_set_and_different_keep_the_setting_and_each_layer_says_so() {
    let (_r, l, h) = host();
    let toml = l.settings().join("industry.toml");
    // The frozen rewrite reads the table by its old name: the host being
    // upgraded holds 1.x settings bytes, driven back through the carry.
    std::fs::write(&toml, as_1_x(&std::fs::read_to_string(&toml).unwrap())).unwrap();
    let before = std::fs::read_to_string(&toml).unwrap();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=1\n{}", app_secrets()),
    );
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    for layer in ID_LAYERS {
        let line = as_1_x(&format!(
            "INDUSTRY_GITHUB_APP_ID unset: {layer} held 1, and 1.0 acted as [adapter] app_id = \
             123456 instead, as 2.0 does"
        ));
        assert_eq!(said.iter().filter(|s| **s == line).count(), 1, "{said:#?}");
        assert!(
            said.iter()
                .any(|s| *s == format!("INDUSTRY_GITHUB_APP_ID removed from {layer}")),
            "{layer}: {said:#?}"
        );
    }
    assert!(
        !said.iter().any(|s| s.contains("is no longer used")),
        "not told to a person to unset: {said:#?}"
    );
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), before);
}

/// 1.0.x with `[adapter] app_id` and the old secret holding the same value:
/// the secret is unset from every layer, and industry.toml stays.
#[test]
fn both_set_and_equal_unset_the_secret_and_keep_the_setting() {
    let (_r, l, h) = host();
    let toml = l.settings().join("industry.toml");
    // The frozen rewrite reads the table by its old name: the host being
    // upgraded holds 1.x settings bytes, driven back through the carry.
    std::fs::write(&toml, as_1_x(&std::fs::read_to_string(&toml).unwrap())).unwrap();
    let before = std::fs::read_to_string(&toml).unwrap();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    let line = as_1_x(
        "INDUSTRY_GITHUB_APP_ID unset: the app's ID is [adapter] app_id in industry.toml, \
                and 2.0 reads it only there",
    );
    assert_eq!(
        said.iter().filter(|s| **s == *line).count(),
        ID_LAYERS.len(),
        "{said:#?}"
    );
    for layer in ID_LAYERS {
        assert!(
            said.iter()
                .any(|s| *s == format!("INDUSTRY_GITHUB_APP_ID removed from {layer}")),
            "{layer}: {said:#?}"
        );
    }
    assert!(
        !said.iter().any(|s| s.starts_with("settings rewritten")),
        "{said:#?}"
    );
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), before);
}

/// The settings as they are before the settings pull adds `[adapter]`.
fn without_github(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    // Either spelling of the table is taken out: the example holds the new
    // name, and a test that meets the frozen rewrite starts from the old.
    let text = text
        .replace("[adapter]\napp_id = 123456\n", "")
        .replace(&as_1_x("[adapter]\napp_id = 123456\n"), "");
    assert!(!text.contains("[adapter]") && !text.contains(&as_1_x("[adapter]")));
    std::fs::write(&toml, text).unwrap();
}

/// 1.0.x with only the old secret, as `industry github setup` left it: the
/// ID moves into `[adapter] app_id`, the release is read as that app, the new
/// release judges the moved settings, and the secret is unset everywhere.
#[test]
fn only_the_secret_moves_into_github_and_is_unset() {
    let (_r, l, h) = host();
    // The host being upgraded holds 1.x settings bytes, and with the table
    // out from under both names the move gives the file the new one alone.
    let toml = l.settings().join("industry.toml");
    std::fs::write(&toml, as_1_x(&std::fs::read_to_string(&toml).unwrap())).unwrap();
    without_github(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    // Neither release needs a table to load: 1.0's load took settings
    // without `[github]`, and 2.0's takes them without `[adapter]`.
    let checked = settings::load(&l.settings());
    assert!(checked.is_ok(), "{:?}", checked.err());
    h.answer_containing("settings check", 0, "");
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    assert!(!h.2.asked().is_empty(), "the release was downloaded");
    // The file held the table under neither name, so the move gives it the
    // new one and says that name as this release words it.
    let moved = "settings rewritten: industry.toml: [adapter] app_id = 123456 added: the app's ID, \
                from INDUSTRY_GITHUB_APP_ID in industry.env, which 1.0 read while industry.toml \
                had no [github]; 2.0 reads it only here, and the workshop, which reads its own \
                clone of the settings repository, waits until a pull request adds it there";
    assert!(said.iter().any(|s| s == moved), "{said:#?}");
    for layer in ID_LAYERS {
        assert!(
            said.iter()
                .any(|s| *s == format!("INDUSTRY_GITHUB_APP_ID removed from {layer}")),
            "{layer}: {said:#?}"
        );
    }
    let s = settings::load(&l.settings()).unwrap();
    assert_eq!(settings::app_id(&s), Ok(123_456));
    assert!(
        !said.iter().any(|s| s.contains("stands in until")),
        "{said:#?}"
    );
}

/// Without `[adapter]`, a factory's layer whose secret held another value
/// than the shared one: 1.0 acted as two apps, and 2.0 acts as one, so the
/// upgrade stops before anything changes and names both.
#[test]
fn only_the_secret_with_a_factory_layer_that_differs_is_refused() {
    let (_r, l, h) = host();
    without_github(&l);
    let toml = l.settings().join("industry.toml");
    let before = std::fs::read_to_string(&toml).unwrap();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("acme-web.env", 0, "INDUSTRY_GITHUB_APP_ID=77\n");
    let (done, _) = said_by(&h, &l, "v9.0.0");
    let e = done.unwrap_err();
    assert!(
        e.contains("INDUSTRY_GITHUB_APP_ID is 123456 in industry.env but 77 in acme-web.env"),
        "{e}"
    );
    assert!(
        e.contains("industry secrets unset INDUSTRY_GITHUB_APP_ID --factory acme-web"),
        "{e}"
    );
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(
        !h.ran("gh ") && !h.ran("systemd-creds encrypt"),
        "{:#?}",
        h.calls.borrow()
    );
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), before);
}

const CHAT: [&str; 3] = ["industry-workshop", "industry-mcp", "industry-millwright"];

/// A host where an earlier release put the chat's programs and skills.
fn with_the_chat(l: &Layout) {
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in CHAT {
        std::fs::write(l.bin().join(p), "old").unwrap();
    }
    std::fs::create_dir_all(l.skills().join("millwright")).unwrap();
    std::fs::write(l.skills().join("millwright/SKILL.md"), "old").unwrap();
}

/// bin, the skills' place, and the folder the programs of a v9.0.0
/// unpacking stand in: under the release's one top folder, where the
/// judge reads them for the swap.
fn paths(l: &Layout) -> (String, String, String) {
    (
        l.bin().display().to_string(),
        l.skills().display().to_string(),
        programs_folder(l, "v9.0.0"),
    )
}

/// The folder the programs of a `tag` unpacking stand in: the flat top
/// for a release that stands flat, `<top>/bin` under the one top folder
/// of a new one.
pub(crate) fn programs_folder(l: &Layout, tag: &str) -> String {
    let new = work(l).join("new");
    (if provision::layout::release_is_new(tag) {
        new.join(provision::layout::top_folder(tag)).join("bin")
    } else {
        new
    })
    .display()
    .to_string()
}

/// The folder the skills of a v9.0.0 unpacking stand in, beside the
/// programs' folder and under the same top folder.
fn release_skills_folder(l: &Layout) -> String {
    work(l)
        .join("new/tehas-industry-v9.0.0/skills")
        .display()
        .to_string()
}

#[test]
fn an_upgrade_puts_the_chats_programs_and_skills_in_place() {
    let (_r, l, h) = host();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let (bin, skills, new) = paths(&l);
    for p in [
        "industry",
        "industry-gateway",
        "industry-workshop",
        "industry-mcp",
        "industry-millwright",
    ] {
        assert!(
            h.ran(&format!("install -m 0755 {new}/{p} {bin}/{p}")),
            "{p}: {:#?}",
            h.calls.borrow()
        );
    }
    let calls = h.calls.borrow();
    let at = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("{line}: {calls:#?}"))
    };
    let skills_src = release_skills_folder(&l);
    let cleared = at(&format!("rm -rf {skills}"));
    let copied = at(&format!("cp -a {skills_src} {skills}"));
    assert!(
        cleared < copied,
        "replaced, so a dropped file does not stay"
    );
    assert!(copied < at(&format!("{bin}/industry init --units-only")));
    // Nothing of the chat was there to keep.
    assert!(!calls.iter().any(|c| c.contains("industry-workshop.prev")));
    assert!(!calls.iter().any(|c| c.contains("skills.prev")));
    drop(calls);
}

#[test]
fn an_upgrade_keeps_the_chats_programs_and_skills_as_prev() {
    let (_r, l, h) = host();
    with_the_chat(&l);
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let (bin, skills, _) = paths(&l);
    for p in CHAT {
        assert!(h.ran(&format!("cp -p {bin}/{p} {bin}/{p}.prev")), "{p}");
    }
    let calls = h.calls.borrow();
    let at = |line: &str| calls.iter().position(|c| c == line).unwrap();
    let kept = at(&format!("cp -a {skills} {skills}.prev"));
    assert!(at(&format!("rm -rf {skills}.prev")) < kept);
    assert!(kept < at(&format!("rm -rf {skills}")));
    drop(calls);
}

#[test]
fn a_failed_check_puts_the_chats_programs_and_skills_back() {
    let (_r, l, h) = host();
    with_the_chat(&l);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (bin, skills, _) = paths(&l);
    let skills_src = release_skills_folder(&l);
    let calls = h.calls.borrow();
    let after = calls
        .iter()
        .position(|c| c == &format!("cp -a {skills_src} {skills}"))
        .unwrap();
    let back = &calls[after + 1..];
    for p in CHAT {
        assert!(
            back.contains(&format!("install -m 0755 {bin}/{p}.prev {bin}/{p}.new")),
            "{p}: {back:#?}"
        );
    }
    let cleared = back
        .iter()
        .position(|c| c == &format!("rm -rf {skills}"))
        .expect("the new skills cleared");
    let restored = back
        .iter()
        .position(|c| c == &format!("cp -a {skills}.prev {skills}"))
        .expect("the old skills back");
    assert!(cleared < restored);
    drop(calls);
}

#[test]
fn a_failed_check_takes_away_what_the_host_did_not_have() {
    let (_r, l, h) = host();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (bin, skills, _) = paths(&l);
    let skills_src = release_skills_folder(&l);
    let calls = h.calls.borrow();
    let after = calls
        .iter()
        .position(|c| c == &format!("cp -a {skills_src} {skills}"))
        .unwrap();
    let back = &calls[after + 1..];
    for p in CHAT {
        assert!(
            back.contains(&format!("rm -f {bin}/{p} {bin}/{p}.new")),
            "{p}: {back:#?}"
        );
    }
    assert!(back.contains(&format!("rm -rf {skills}")), "{back:#?}");
    assert!(!back.iter().any(|c| c.contains("skills.prev")), "{back:#?}");
    drop(calls);
}

#[test]
fn a_release_without_the_skills_puts_the_old_one_back() {
    let (_r, l, h) = host();
    with_the_chat(&l);
    let (bin, skills, _) = paths(&l);
    let skills_src = release_skills_folder(&l);
    h.answer(&format!("cp -a {skills_src}"), 1, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("is back in place"), "{e}");
    for p in [
        "industry",
        "industry-gateway",
        "industry-workshop",
        "industry-mcp",
        "industry-millwright",
    ] {
        assert!(
            h.ran(&format!("install -m 0755 {bin}/{p}.prev {bin}/{p}")),
            "{p}"
        );
    }
    assert!(h.ran(&format!("cp -a {skills}.prev {skills}")));
}

#[test]
fn skills_that_cannot_be_kept_are_left_as_they_are() {
    let (_r, l, h) = host();
    with_the_chat(&l);
    let (bin, skills, _) = paths(&l);
    h.answer(&format!("cp -a {skills} {skills}.prev"), 1, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("nothing was changed"), "{e}");
    let calls = h.calls.borrow();
    assert!(
        !calls.iter().any(|c| c == &format!("rm -rf {skills}")),
        "the skills in use stay: {calls:#?}"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("install -m 0755") && c.ends_with(&format!("{bin}/industry")))
    );
    drop(calls);
}

#[test]
fn what_an_earlier_upgrade_left_is_cleared_before_the_unpack() {
    let (_r, l, h) = host();
    // An earlier upgrade that stopped after its unpack leaves its release
    // here; a skill file it had must not reach the new skills. The walk
    // writes no member through a name that exists, so what stands here
    // must truly go before it reads.
    let left = release_skills_folder(&l);
    make_owned(&l, &Path::new(&left).join("gone"));
    std::fs::write(format!("{left}/gone/SKILL.md"), "stale").unwrap();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let work_at = work(&l).display().to_string();
    let new = work(&l).join("new").display().to_string();
    let calls = h.calls.borrow();
    let at = |line: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(line))
            .unwrap_or_else(|| panic!("{line}: {calls:#?}"))
    };
    let cleared = at(&format!("rm -rf {work_at}"));
    assert!(cleared < at(&format!("install -d -m 0700 {new}")));
    // The unpack is the host's own walk, not a root-run tar: the release
    // it read stands on the disk under its top folder.
    assert!(!calls.iter().any(|c| c.starts_with("tar ")), "{calls:#?}");
    assert!(
        work(&l)
            .join("new/tehas-industry-v9.0.0/bin/industry")
            .is_file()
    );
    drop(calls);
}

/// The settings with a `[workshop]` for acme-web.
pub(crate) fn with_workshop_settings(l: &Layout) {
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    // `[workshop]` needs its pool to have a model server; the example's has none.
    assert!(text.contains("\nservers = []\n"));
    let mut text = text.replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
}

/// The workshop's container is here when `there` names it.
pub(crate) fn containers(h: &Host, there: &[&str]) {
    if there.contains(&"workshop") {
        h.port().machine(&workshop(), Presence::Running);
    }
}

pub(crate) fn workshop() -> Target {
    Target::Service(Service::Workshop)
}

/// Whether the port was asked about the workshop's container.
fn asked_for_the_workshop(h: &Host) -> bool {
    !h.port().never(|c| *c == Call::Exists(workshop()))
}

/// The `workshop create` an upgrade runs, as `systemd-run` is called for it.
pub(crate) fn workshop_create_line(h: &Host) -> Option<String> {
    h.calls
        .borrow()
        .iter()
        .find(|c| c.starts_with("systemd-run") && c.contains(" workshop create --repo "))
        .cloned()
}

#[test]
fn an_upgrade_brings_the_workshops_container_up_to_date_after_the_check() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    let mut said = Vec::new();
    run(
        &h,
        &l,
        CURRENT,
        Some("v9.0.0"),
        false,
        signed,
        &mut |s: &str| {
            said.push(s.to_owned());
        },
    )
    .unwrap();
    let bin = l.bin().display().to_string();
    let line = workshop_create_line(&h).unwrap_or_else(|| panic!("{:#?}", h.calls.borrow()));
    // The new program, as root, with the settings the host uses.
    assert!(line.contains("--uid=root"), "{line}");
    assert!(
        line.contains(&format!(
            "industry-elevated {bin}/industry workshop create --repo "
        )),
        "{line}"
    );
    let calls = h.calls.borrow();
    let at = |line: &str| calls.iter().position(|c| c.starts_with(line)).unwrap();
    assert!(
        at("systemctl is-active") < at("systemd-run"),
        "the host's check passes first: {calls:#?}"
    );
    drop(calls);
    assert!(asked_for_the_workshop(&h));
    assert!(said.iter().any(|s| s == "upgraded to v9.0.0"), "{said:#?}");
    // A unit of its own, ended by systemd a little before the host stops
    // waiting, and the host's wait is the bring-up's bound.
    assert!(
        line.starts_with(&format!(
            "systemd-run --unit={BRING_UP_UNIT} -p RuntimeMaxSec=8910 --pipe --wait "
        )),
        "{line}"
    );
    let bounds = h.bounds.borrow();
    assert_eq!(
        bounds
            .iter()
            .filter(|(l, _)| l.starts_with("systemd-run"))
            .map(|(_, b)| *b)
            .collect::<Vec<_>>(),
        [BRING_UP_BOUND],
        "{bounds:#?}"
    );
}

/// The release now in place answers that its `workshop create` takes the lock
/// of `at`, in place of the one that stands for the workshop's container.
fn takes_the_lock(h: &Host, at: &Path) {
    let said = format!("{}\n", at.display());
    h.answer_containing("bin/industry workshop lock", 0, &said);
}

/// While a `workshop create` is at work an upgrade stops with the host as it
/// was. One at work keeps the container from before the swap, or the way back.
/// Where the release's own `create` takes the same lock, it has it from there
/// on, and is told to wait for its turn. Where that release does not say so,
/// the upgrade keeps it until that `create` has ended, since an unset in between
/// would find no copy of a key that is written after it.
#[test]
fn an_upgrade_and_a_create_are_never_at_work_together() {
    use service_containers::workshop::{Stop, WAITS, alone, lock_file};
    let bring_up = "bring the workshop's container up to date";
    for tag in ["v9.0.0", "v1.0.0"] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        let create = alone(&l, "workshop create");
        assert!(create.is_ok());
        let before = std::fs::read(l.bin().join("industry")).ok();
        let e = run(&h, &l, CURRENT, Some(tag), true, signed, &mut quiet()).unwrap_err();
        assert!(e.contains("at work on the workshop's container"), "{e}");
        assert!(e.contains("industry workshop create, process "), "{e}");
        assert_eq!(std::fs::read(l.bin().join("industry")).ok(), before);
        assert!(workshop_create_line(&h).is_none());
        assert_eq!(program_taken_down(&h), 0);
        assert!(h.port().never(|c| matches!(c, Call::Exec(..))));
        let calls = h.calls.borrow();
        assert!(!calls.iter().any(|c| c.contains(".prev")), "{calls:#?}");
        let another = Path::new("/run/another.lock");
        for says in [None, Some(another), Some(Path::new(""))] {
            // Its lines, each with who had the container.
            let (_r, l, h) = host();
            with_workshop_settings(&l);
            containers(&h, &["workshop"]);
            let ours = lock_file(&l);
            let same = says == Some(Path::new(""));
            if let Some(at) = says {
                takes_the_lock(&h, if same { &ours } else { at });
            }
            let mut said = Vec::new();
            run(&h, &l, CURRENT, Some(tag), true, signed, &mut |s: &str| {
                let had = match alone(&l, "workshop create") {
                    Ok(_) => false,
                    Err(Stop::Failed(why)) => why.contains(": industry upgrade, process "),
                    Err(Stop::Settings(why)) => panic!("{why}"),
                };
                said.push((s.to_owned(), had));
            })
            .unwrap();
            let first = said.iter().position(|(_, had)| *had).unwrap();
            let end = said.iter().position(|(s, _)| s == bring_up).unwrap();
            assert!(said[first..end].iter().all(|(_, had)| *had), "{said:#?}");
            assert!(
                said[end..].iter().all(|(_, had)| *had != same),
                "{says:?}: {said:#?}"
            );
            assert!(alone(&l, "workshop create").is_ok(), "it ended");
            let line = workshop_create_line(&h).unwrap();
            let waits = line.contains(&format!(" --setenv={WAITS}=1 "));
            assert_eq!(waits, same, "{line}");
            for held in ["keep", "upgraded to"] {
                let at = said.iter().position(|(s, _)| s.starts_with(held));
                assert!(at.is_some_and(|at| at >= first && at < end), "{said:#?}");
            }
        }
    }
}

/// Another run that comes between the upgrade and the `workshop create` it starts
/// is waited for: that create says so, and has the container after it.
#[test]
fn a_run_between_an_upgrade_and_its_create_is_waited_for() {
    use service_containers::workshop::{Alone, alone, in_turn, lock_file};
    use std::sync::{Arc, Mutex};
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    takes_the_lock(&h, &lock_file(&l));
    let between: Arc<Mutex<Option<Alone>>> = Arc::default();
    let said = Arc::new(Mutex::new(Vec::new()));
    let (theirs, words, at) = (Arc::clone(&between), Arc::clone(&said), l.clone());
    let waits = service_containers::workshop::WAITS;
    h.does(&format!(" --setenv={waits}=1 "), move || {
        let long = Duration::from_secs(120);
        let held = in_turn(&at, "workshop create", long, &mut |line| {
            words.lock().unwrap().push(line.to_owned());
            assert!(theirs.lock().unwrap().take().is_some(), "nobody was there");
        });
        assert!(held.is_ok());
    });
    run(
        &h,
        &l,
        CURRENT,
        Some("v9.0.0"),
        true,
        signed,
        &mut |s: &str| {
            if s == "bring the workshop's container up to date" {
                *between.lock().unwrap() = Some(alone(&l, "secrets unset").unwrap());
            }
        },
    )
    .unwrap();
    let said = said.lock().unwrap();
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].contains("industry secrets unset, process "),
        "{said:#?}"
    );
}

/// Every file under `dir`, and every link, with what it holds, but for the locks
/// of an upgrade.
fn all_of(dir: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut all = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let at = entry.unwrap().path();
        if at.is_symlink() {
            let to = std::fs::read_link(&at).unwrap();
            all.insert(at, to.into_os_string().into_encoded_bytes());
        } else if at.is_dir() {
            all.insert(at.clone(), Vec::new());
            all.extend(all_of(&at));
        } else if !at.to_string_lossy().contains("/run/industry-upgrade") {
            all.insert(at.clone(), std::fs::read(&at).unwrap());
        }
    }
    all
}

/// An upgrade that a person starts while another is at work: refused, with
/// nothing asked of anybody and nothing changed.
fn a_second_is_refused(l: &Layout, holder: &str) {
    let h = Host::default();
    let before = all_of(&l.root);
    let mut said = Vec::new();
    let done = run(
        &h,
        l,
        CURRENT,
        Some("v9.0.0"),
        true,
        signed,
        &mut |s: &str| {
            said.push(s.to_owned());
        },
    );
    let why = done.unwrap_err();
    let named = format!("on this host: {holder}, process {}.", std::process::id());
    assert!(why.starts_with("another upgrade is at work "), "{why}");
    assert!(why.contains(&named), "{why}");
    assert!(all_of(&l.root) == before, "it changed a file");
    assert!(h.calls.borrow().is_empty(), "{:#?}", h.calls.borrow());
    assert!(h.port().calls().is_empty() && h.2.asked().is_empty());
    assert!(said.is_empty(), "{said:#?}");
}

/// The two locks of an upgrade are free.
fn the_next_may_begin(l: &Layout) {
    for name in ["industry-upgrade.lock", "industry-upgrade-folder.lock"] {
        let at = l.names_lock().with_file_name(name);
        assert!(files::Lock::new().take(&at).is_ok(), "{name}");
    }
}

/// One upgrade at a time, from before its first change to its end, forward, on
/// the way back and where it puts the release of before back.
#[test]
fn a_second_upgrade_changes_nothing() {
    for (tag, fails) in [("v9.0.0", false), ("v1.0.0", false), ("v9.0.0", true)] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        if fails {
            h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
        }
        let mut lines = 0;
        let done = run(&h, &l, CURRENT, Some(tag), true, signed, &mut |_: &str| {
            lines += 1;
            a_second_is_refused(&l, "industry upgrade");
        });
        assert_eq!(done.is_err(), fails, "{tag}: {done:?}");
        assert!(lines > 10, "{tag}: {lines}");
        the_next_may_begin(&l);
    }
}

/// Where the new release's own program finishes the upgrade, it goes on beside
/// the one that waits for it. A second upgrade is refused before the hand-over,
/// all through it, and until the first has ended. A release that knows no lock
/// may be the one it is handed to, and is as much alone.
#[test]
fn a_second_upgrade_beside_a_hand_over_changes_nothing() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    for knows in [true, false] {
        let (_r, l, h) = host();
        let toml = l.settings().join("industry.toml");
        let readable = std::fs::read_to_string(&toml).unwrap();
        with_an_unknown_table(&l);
        h.answer_containing("settings check", 0, "");
        let went = std::sync::Arc::new(AtomicUsize::new(0));
        let (at, lines) = (l.clone(), std::sync::Arc::clone(&went));
        h.does(" upgrade --continue ", move || {
            a_second_is_refused(&at, "industry upgrade");
            if !knows {
                lines.fetch_add(1, Ordering::Relaxed);
                return;
            }
            std::fs::write(&toml, &readable).unwrap();
            stand_unpack(&at, "v9.0.0");
            let child = Host::default();
            child.answer("systemd-creds decrypt", 0, &app_secrets());
            let from = format!("v{CURRENT}");
            carry_on(
                &child,
                &at,
                &unpacked(&at),
                "v9.0.0",
                &from,
                &mut |_: &str| {
                    lines.fetch_add(1, Ordering::Relaxed);
                    a_second_is_refused(&at, "industry upgrade");
                },
            )
            .unwrap();
            a_second_is_refused(&at, "industry upgrade");
        });
        let mut said = 0;
        run(
            &h,
            &l,
            CURRENT,
            Some("v9.0.0"),
            true,
            signed,
            &mut |_: &str| {
                said += 1;
                a_second_is_refused(&l, "industry upgrade");
            },
        )
        .unwrap();
        assert!(said > 3 && went.load(Ordering::Relaxed) > 0);
        the_next_may_begin(&l);
    }
}

/// The new release's program is as much alone where nobody holds a lock for it:
/// the release that handed it the upgrade takes none, or was killed meanwhile.
/// It takes nobody's word that it may go on beside an upgrade that has not
/// handed it the folder.
#[test]
fn the_program_that_finishes_an_upgrade_is_alone_by_itself() {
    let (_r, l, h) = host();
    stand_unpack(&l, "v9.0.0");
    let mut lines = 0;
    carry_on(&h, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut |_: &str| {
        lines += 1;
        a_second_is_refused(&l, "industry upgrade --continue");
    })
    .unwrap();
    assert!(lines > 3, "{lines}");
    the_next_may_begin(&l);

    let (_r, l, h) = host();
    let mut tried = false;
    run(
        &h,
        &l,
        CURRENT,
        Some("v9.0.0"),
        true,
        signed,
        &mut |_: &str| {
            if !tried && unpacked(&l).is_file() {
                tried = true;
                let before = all_of(&l.root);
                let other = Host::default();
                let done = carry_on(&other, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut quiet());
                let why = done.unwrap_err();
                assert!(why.starts_with("another upgrade is at work "), "{why}");
                assert!(all_of(&l.root) == before && other.calls.borrow().is_empty());
            }
        },
    )
    .unwrap();
    assert!(tried);
}

/// Which locks some run has, in the order they are taken: an upgrade's, the
/// container's, `layer`'s, the one of the proxy's names and the rows'.
fn locks_held(l: &Layout, layer: &str) -> [bool; 5] {
    let names = l.names_lock();
    let rows = provision::rows_file(l).with_extension("lock");
    std::fs::create_dir_all(rows.parent().unwrap()).unwrap();
    [
        names.with_file_name("industry-upgrade.lock"),
        service_containers::workshop::lock_file(l),
        names.with_file_name(format!("industry-secrets-{layer}.lock")),
        names,
        rows,
    ]
    .map(|at| matches!(files::Lock::new().take(&at), Err(files::Locked::Held(_))))
}

/// An upgrade that finds a secret no release reads any more takes it out of
/// both layers the workshop reads while it has the container, and is not in its
/// own way: it has its own lock, the container's and that layer's then, and not
/// yet the ones of the proxy's names and of the rows, which come after them.
#[test]
fn an_upgrade_unsets_a_secret_while_it_has_the_container() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    let toml = l.settings().join("industry.toml");
    std::fs::write(&toml, as_1_x(&std::fs::read_to_string(&toml).unwrap())).unwrap();
    let held = format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets());
    h.answer("systemd-creds decrypt", 0, &held);
    let locks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    for layer in ID_LAYERS {
        let (at, to) = (l.clone(), locks.clone());
        h.does(&format!("encrypt --name={layer}"), move || {
            to.borrow_mut().push(locks_held(&at, layer));
        });
    }
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    assert_eq!(
        locks.take(),
        [[true, true, true, false, false]; ID_LAYERS.len()]
    );
    for layer in ID_LAYERS {
        let line = format!("INDUSTRY_GITHUB_APP_ID removed from {layer}");
        assert!(said.contains(&line), "{layer}: {said:#?}");
    }
    assert!(workshop_create_line(&h).is_some());
}

/// The unit the upgrade's bring-up runs as.
const BRING_UP_UNIT: &str = "industry-upgrade-workshop.service";
/// How long the upgrade waits for the bring-up: two hours, and the half hour
/// that it may wait for its turn.
const BRING_UP_BOUND: Duration = Duration::from_secs(150 * 60);

/// A bring-up that runs out its bound may still be running or done: the
/// unit is told to stop, the words name it to wait for or stop, and the
/// host's upgrade stays, since it passed its check.
#[test]
fn a_bring_up_past_its_bound_stops_its_unit_and_names_it() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    h.times_out("systemd-run");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        format!(
            "upgraded to v9.0.0, but the workshop's container did not report taking it: \
             bring the workshop's container up to date: systemd-run: no answer in 9000s: \
             it may still be running or done; {BRING_UP_UNIT} was told to stop\n\
             if {BRING_UP_UNIT} is still running, wait for it or `systemctl stop` it first; \
             then sudo industry workshop create brings it up to date again"
        )
    );
    assert!(
        h.ran(&format!("systemctl stop --no-block {BRING_UP_UNIT}")),
        "{:#?}",
        h.calls.borrow()
    );
    let bin = l.bin().display().to_string();
    assert!(!h.ran(&format!("install -m 0755 {bin}/industry.prev")));
}

/// A bring-up whose run was stopped by a termination signal says so and
/// names the command that finishes it: systemd counts such an end as clean
/// and would report it as a done bring-up, with the container not brought
/// up (tehas-app/tehas-industry#2942).
#[test]
fn a_stopped_bring_up_says_the_run_was_stopped() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    h.answer_containing(" workshop create --repo", 143, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        format!(
            "upgraded to v9.0.0, but the workshop's container did not report taking it: \
             bring the workshop's container up to date: the run was stopped by a termination \
             signal\n\
             if {BRING_UP_UNIT} is still running, wait for it or `systemctl stop` it first; \
             then sudo industry workshop create brings it up to date again"
        )
    );
}

/// A bring-up that fails by an exit code keeps its old words: the code and
/// the first error line, as before the stopped end had words of its own.
#[test]
fn a_bring_up_that_fails_by_code_keeps_its_old_words() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    h.answer_containing(" workshop create --repo", 5, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert_eq!(
        e,
        format!(
            "upgraded to v9.0.0, but the workshop's container did not report taking it: \
             bring the workshop's container up to date: exit 5: it said \"failed\"\n\
             if {BRING_UP_UNIT} is still running, wait for it or `systemctl stop` it first; \
             then sudo industry workshop create brings it up to date again"
        )
    );
}

/// An upgrade has nftables in the workshop before it replaces a program:
/// where that fails, the host and the workshop stay as they were.
#[test]
fn an_upgrade_installs_nftables_before_it_replaces_a_program() {
    let lacks = |code: i32| {
        let (r, l, h) = host();
        with_workshop_settings(&l);
        nftables_ends(&h, code);
        let done = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet());
        let bin = l.bin().display().to_string();
        let placed =
            h.calls.borrow().iter().any(|c| {
                c.starts_with("install -m 0755") && c.contains(&format!("{bin}/industry"))
            });
        drop(r);
        (done, placed)
    };
    let (done, placed) = lacks(100);
    let e = done.unwrap_err();
    assert!(
        e.contains("nftables") && e.contains("this run changed nothing"),
        "{e}"
    );
    assert!(!placed, "a program was replaced");
    let (done, placed) = lacks(0);
    done.unwrap();
    assert!(placed);
}

/// A guest in which nftables is asked for and ends with `code`.
pub(crate) fn nftables_ends(h: &Host, code: i32) {
    containers(h, &["workshop"]);
    h.port().guest(move |_, run, _, _| {
        let args = run.cmd.args();
        let has = |w: &str| args.iter().any(|a| a.contains(w));
        let ended = match (has("command -v nft"), has("nftables")) {
            (true, _) => 1,
            (_, true) => code,
            _ => return None,
        };
        Some(provision::Ran {
            ended: provision::Ended::Exit(ended),
            stdout: Vec::new(),
            said: "E: no such package".to_owned(),
        })
    });
}

/// Where nftables cannot be had the run changed nothing on the host, as it
/// says: the settings that a good run rewrites are as they were.
#[test]
fn an_upgrade_without_nftables_rewrites_no_setting() {
    for code in [100, 0] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        with_an_old_millwright_name(&l);
        nftables_ends(&h, code);
        let env = l.settings().join("factories/acme-web/instance.env");
        let before = std::fs::read_to_string(&env).unwrap();
        let (done, said) = said_by(&h, &l, "v9.0.0");
        assert_eq!(done.is_err(), code == 100, "{done:?}");
        let rewrote = said.iter().any(|s| s.starts_with("settings rewritten: "));
        assert_eq!(rewrote, code == 0, "{said:#?}");
        let same = std::fs::read_to_string(&env).unwrap() == before;
        assert_eq!(same, code == 100);
    }
}

#[test]
fn without_a_workshop_in_the_settings_the_upgrade_leaves_incus_alone() {
    let (_r, l, h) = host();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(!asked_for_the_workshop(&h), "{:#?}", h.port().calls());
    assert!(workshop_create_line(&h).is_none());
}

#[test]
fn a_workshop_whose_container_is_not_there_is_not_made_by_an_upgrade() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &[]);
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(
        workshop_create_line(&h).is_none(),
        "{:#?}",
        h.calls.borrow()
    );
}

/// A strict read that cannot answer is not a container that is not there:
/// the upgrade says it cannot tell, brings nothing up, and stays upgraded.
#[test]
fn a_workshop_container_that_cannot_be_told_says_so_and_makes_nothing() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    h.port().exists_as(
        &workshop(),
        Err(MachineFault::Unreachable(Said::new(
            "cannot reach the machine host",
        ))),
    );
    let mut said = Vec::new();
    run(
        &h,
        &l,
        CURRENT,
        Some("v9.0.0"),
        false,
        signed,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    assert!(
        said.iter().any(|s| {
            s == "cannot tell whether the workshop container is here: \
                  cannot reach the machine host; workshop create brings it up"
        }),
        "{said:#?}"
    );
    assert!(asked_for_the_workshop(&h));
    assert!(
        workshop_create_line(&h).is_none(),
        "{:#?}",
        h.calls.borrow()
    );
}

#[test]
fn a_failed_check_leaves_the_workshops_container_alone() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        workshop_create_line(&h).is_none(),
        "{:#?}",
        h.calls.borrow()
    );
}

#[test]
fn a_workshop_that_does_not_take_the_release_says_so_and_keeps_the_host_upgraded() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    h.answer("systemd-run", 1, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("upgraded to v9.0.0"), "{e}");
    assert!(e.contains("sudo industry workshop create"), "{e}");
    // Whatever ended the bring-up, the words say to let its unit end first.
    assert!(
        e.contains(&format!(
            "if {BRING_UP_UNIT} is still running, wait for it or `systemctl stop` it first"
        )),
        "{e}"
    );
    let bin = l.bin().display().to_string();
    assert!(
        !h.ran(&format!("install -m 0755 {bin}/industry.prev")),
        "the host's upgrade passed its check and stays: {:#?}",
        h.calls.borrow()
    );
}

/// The example's settings with `[millwright]` over acme-web, and its unit
/// written as `init --units-only` would.
fn with_millwright(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml)
        .unwrap()
        .replace(
            "servers = []",
            "servers = [{ url = \"https://models.example.org/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" }]",
        );
    std::fs::write(
        &toml,
        format!(
            "{text}\n[millwright]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\ntickets = \"/srv/industry/archive/tickets.db\"\nfactories = [\"acme-web\"]\n"
        ),
    )
    .unwrap();
    let env = l.settings().join("factories/acme-web/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(&env, text).unwrap();
    let factories = vec!["acme-web".to_owned()];
    industry_host::write_units(l, &l.settings(), Some(&factories), &mut || Ok(())).unwrap();
}

#[test]
fn a_failed_millwright_run_before_the_upgrade_does_not_roll_it_back() {
    let (_r, l, h) = host();
    with_millwright(&l);
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "exit-code\n",
    );
    let mut said = Vec::new();
    run(
        &h,
        &l,
        CURRENT,
        Some("v9.0.0"),
        false,
        signed,
        &mut |x: &str| said.push(x.to_owned()),
    )
    .unwrap();
    assert!(h.ran("systemctl try-restart industry-millwright.timer"));
    assert!(
        said.iter()
            .any(|x| x.contains("last run failed: exit-code")),
        "{said:#?}"
    );
    let bin = l.bin().display().to_string();
    assert!(
        !h.ran(&format!("install -m 0755 {bin}/industry.prev")),
        "no rollback"
    );
}

// --- Skills from other repositories ---------------------------------------------

/// The commit a fresh world's first push makes: the one the skills
/// repositories' tags name here, each in its own world.
fn skills_commit() -> String {
    tehas_ports::fake::World::new()
        .push("main", "skills", "someone")
        .as_str()
        .to_owned()
}

/// The settings with one `[[skills]]` at a tag, the code host holding it,
/// the release's skills and the repository's as the unpacks leave them.
fn with_skills_repo(l: &Layout, h: &Host) {
    with_skills_repo_tagged(l, h, true);
}

/// `with_skills_repo`, the tag there on the code host or not.
fn with_skills_repo_tagged(l: &Layout, h: &Host, tagged: bool) {
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[[skills]]\nrepo = \"acme/skills\"\nref = \"v1.0.0\"\npath = \"skills\"\n");
    std::fs::write(&toml, text).unwrap();
    // Private: read as the App, with a token over it alone.
    let world = h.1.world("acme/skills").private();
    let commit = world.push("main", "skills", "someone");
    assert_eq!(commit.as_str(), skills_commit());
    if tagged {
        let _ = world.tag("v1.0.0", &commit);
    }
    // The release's own skills need no pre-making: the host unpacks them
    // from the tarball it downloaded, through the walk.
    let repo = work(l).join("repos/0/skills");
    for s in ["deploy", "review"] {
        std::fs::create_dir_all(repo.join(s)).unwrap();
        std::fs::write(repo.join(s).join("SKILL.md"), format!("# {s}\n")).unwrap();
    }
    // Not a skill: no SKILL.md.
    std::fs::create_dir_all(repo.join("notes")).unwrap();
}

#[test]
fn an_upgrade_puts_a_repositorys_skills_beside_the_releases() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    let mut said = Vec::new();
    run(
        &h,
        &l,
        CURRENT,
        Some("v9.0.0"),
        false,
        signed,
        &mut |s: &str| {
            said.push(s.to_owned());
        },
    )
    .unwrap();
    let (bin, skills, _) = paths(&l);
    let repo = work(&l).join("repos/0/skills").display().to_string();
    let calls = h.calls.borrow();
    let at = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("{line}: {calls:#?}"))
    };
    let release = at(&format!("cp -a {} {skills}", release_skills_folder(&l)));
    let deploy = at(&format!("cp -a {repo}/deploy {skills}/deploy"));
    let review = at(&format!("cp -a {repo}/review {skills}/review"));
    let record = at(&format!(
        "install -m 0644 {} {skills}/REPOS",
        work(&l).join("REPOS").display()
    ));
    assert!(release < deploy && deploy < review && review < record);
    assert!(record < at(&format!("{bin}/industry init --units-only")));
    assert!(!calls.iter().any(|c| c.contains("/notes")), "{calls:#?}");
    drop(calls);
    let text = std::fs::read_to_string(work(&l).join("REPOS")).unwrap();
    assert_eq!(
        settings::installed_skill_repos(&text),
        vec![settings::InstalledSkillRepo {
            repo: "acme/skills".to_owned(),
            commit: skills_commit(),
            git_ref: "v1.0.0".to_owned(),
            skills: vec!["deploy".to_owned(), "review".to_owned()],
        }]
    );
    assert!(
        said.iter().any(|s| s.contains("skills of acme/skills at")
            && s.contains(&skills_commit())
            && s.contains("deploy, review")),
        "{said:#?}"
    );
}

/// A private skills repository is read as the App, with a token that
/// reads code over it alone, which the host never holds; `gh` is not
/// asked.
#[test]
fn a_repositorys_skills_are_read_as_the_app_over_it_alone() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(!h.calls.borrow().iter().any(|c| c.starts_with("gh ")));
    assert!(
        h.1.read_as_files("acme/skills") >= 2,
        "the tag and the tarball"
    );
    assert!(
        h.1.reaches()
            .iter()
            .any(|(repo, kind)| repo == "acme/skills" && *kind == "app")
    );
    assert!(work(&l).join("repos/0.tar.gz").is_file());
}

/// A public skills repository pinned by a tag is read with no account:
/// git tells the tag's commit, an annotated tag's the one it leads to, and
/// the tarball is the one of that commit.
#[test]
fn a_public_repositorys_tag_is_read_with_no_account() {
    let (_r, l, h) = host();
    let commit = skills_commit();
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[[skills]]\nrepo = \"acme/open\"\nref = \"v1.0.0\"\n");
    std::fs::write(&toml, text).unwrap();
    let world = h.1.world("acme/open");
    assert_eq!(world.push("main", "skills", "someone").as_str(), commit);
    // The site answers no ask for a tag without an account.
    h.1.fail(
        "acme/open",
        Op::CodeHost(CodeHostOp::ResolveTag),
        Fault::SignedOut,
    );
    let object = "0123456789abcdef0123456789abcdef01234567";
    h.answer_containing(
        "ls-remote",
        0,
        &format!("{object}\trefs/tags/v1.0.0\n{commit}\trefs/tags/v1.0.0^{{}}\n"),
    );
    let skill = work(&l).join("repos/0/deploy");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "# deploy\n").unwrap();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let record = std::fs::read_to_string(work(&l).join("REPOS")).unwrap();
    let put = settings::installed_skill_repos(&record);
    assert_eq!((put[0].commit.as_str(), put.len()), (commit.as_str(), 1));
    assert_eq!(h.1.read_as_files("acme/open"), 0, "no token");
    assert_eq!(
        h.1.sent_by("acme/open", &Actor::Anonymous),
        2,
        "its facts and its tarball"
    );
}

fn nothing_changed(h: &Host, l: &Layout) {
    let (_, skills, _) = paths(l);
    let calls = h.calls.borrow();
    assert!(
        !calls.iter().any(|c| c.contains(".prev")
            || c == &format!("rm -rf {skills}")
            || c.starts_with("install -m 0755")),
        "{calls:#?}"
    );
}

#[test]
fn a_repository_this_machine_cannot_read_stops_before_any_change() {
    let (_r, l, h) = host();
    with_skills_repo_tagged(&l, &h, false);
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    // The asking reads through the seam, not through `gh`: the refusal
    // says the ref names nothing, which is what a machine that is not
    // let in the repository gets for its ref.
    assert!(e.contains("neither a full commit nor a tag of it"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    nothing_changed(&h, &l);
}

#[test]
fn a_tarball_that_does_not_come_stops_before_any_change() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    h.1.fail(
        "acme/skills",
        Op::CodeHost(CodeHostOp::Archive),
        Fault::Forbidden,
    );
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    nothing_changed(&h, &l);
}

#[test]
fn a_repository_skill_named_as_a_release_skill_stops_before_any_change() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    let repo = work(&l).join("repos/0/skills/millwright");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("SKILL.md"), "mine").unwrap();
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("skills acme/skills: skill millwright is one of the release's skills"),
        "{e}"
    );
    assert!(e.contains("nothing was changed"), "{e}");
    nothing_changed(&h, &l);
}

#[test]
fn a_skill_in_two_repositories_stops_before_any_change() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(&format!(
        "\n[[skills]]\nrepo = \"other/more\"\nref = \"{}\"\n",
        skills_commit()
    ));
    std::fs::write(&toml, text).unwrap();
    let commit = h.1.world("other/more").push("main", "theirs", "someone");
    assert_eq!(commit.as_str(), skills_commit());
    let other = work(&l).join("repos/1/deploy");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("SKILL.md"), "theirs").unwrap();
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("skills other/more: skill deploy is a skill of acme/skills too"),
        "{e}"
    );
    // Pinned by commit: no tag is asked for, only the tarball, read with
    // no credential, the repository being public.
    assert_eq!(
        h.1.sent_by("other/more", &Actor::Anonymous),
        2,
        "its facts and its tarball"
    );
    nothing_changed(&h, &l);
}

/// The tag the host runs, named, is put in place again with the skills that
/// wait, a pre-release's too, and its units are restarted.
#[test]
fn a_changed_skills_repository_upgrades_the_release_in_place_without_force() {
    for current in [CURRENT, "1.2.3-beta.2"] {
        let (_r, l, h) = host();
        with_skills_repo(&l, &h);
        let same = format!("v{current}");
        released(&h, &same);
        run(&h, &l, current, Some(&same), false, signed, &mut quiet()).unwrap();
        let (bin, skills, _) = paths(&l);
        let repo = work(&l).join("repos/0/skills").display().to_string();
        assert!(h.ran(&format!("cp -a {repo}/deploy {skills}/deploy")));
        assert!(h.ran(&format!("{bin}/industry init --units-only")));
        assert!(h.ran("systemctl try-restart industry-loop.service"));
    }
}

/// On a pre-release the newest release is the stable one before it: without
/// a version the skills that wait are not put in place, and nothing changes.
#[test]
fn skills_that_wait_on_a_pre_release_need_its_tag_named() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    h.2.put("latest", b"v1.0.0\n");
    let e = run(&h, &l, "1.2.3-beta.2", None, false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("v1.0.0 is not newer"), "{e}");
    nothing_changed(&h, &l);
}

#[test]
fn skills_in_place_as_the_settings_name_them_need_force_for_the_same_release() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    std::fs::create_dir_all(l.skills()).unwrap();
    std::fs::write(
        l.skills().join("REPOS"),
        format!("acme/skills {} v1.0.0 deploy review\n", skills_commit()),
    )
    .unwrap();
    let same = format!("v{CURRENT}");
    let e = run(&h, &l, CURRENT, Some(&same), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("--force"), "{e}");
}

#[test]
fn a_failed_check_puts_the_repositories_skills_of_before_back() {
    let (_r, l, h) = host();
    with_the_chat(&l);
    with_skills_repo(&l, &h);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (_, skills, _) = paths(&l);
    let calls = h.calls.borrow();
    let at = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("{line}: {calls:#?}"))
    };
    // skills.prev holds the whole directory, the repositories' skills and
    // their record among it.
    assert!(at(&format!("cp -a {skills} {skills}.prev")) < at(&format!("rm -rf {skills}")));
    let record = calls
        .iter()
        .position(|c| c.ends_with(&format!("{skills}/REPOS")))
        .unwrap();
    let back = calls
        .iter()
        .rposition(|c| c == &format!("cp -a {skills}.prev {skills}"))
        .unwrap();
    assert!(record < back);
    drop(calls);
}

/// A release that carries a program this upgrade's lists do not name, as
/// v0.19.0 carried industry-patrol for a host on v0.18.1 (#753), beside the
/// laptop's of a release before 2.4, which a host never puts in place.
fn with_a_later_program(l: &Layout) {
    let (_, _, new) = paths(l);
    make_owned(l, Path::new(&new));
    // Not the release's `industry-workshop`: the unpacking brings that,
    // and the walk writes no member through a name that exists.
    for p in ["industry-later", "industry-fleet"] {
        std::fs::write(format!("{new}/{p}"), "new").unwrap();
    }
    // Not a program of the release.
    std::fs::write(format!("{new}/install"), "new").unwrap();
    std::fs::create_dir_all(format!("{new}/industry-dir")).unwrap();
}

#[test]
fn a_program_this_upgrade_does_not_name_is_put_in_place_from_the_release() {
    let (_r, l, h) = host();
    with_a_later_program(&l);
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let (bin, _, new) = paths(&l);
    assert!(
        h.ran(&format!(
            "install -m 0755 {new}/industry-later {bin}/industry-later"
        )),
        "{:#?}",
        h.calls.borrow()
    );
    for p in ["industry-fleet", "install", "industry-dir"] {
        assert!(
            !h.ran(&format!("install -m 0755 {new}/{p} {bin}/{p}")),
            "{p}: {:#?}",
            h.calls.borrow()
        );
    }
    // Nothing of it was there to keep.
    assert!(!h.ran(&format!(
        "cp -p {bin}/industry-later {bin}/industry-later.prev"
    )));
}

#[test]
fn a_failed_check_takes_away_a_later_program_the_host_did_not_have() {
    let (_r, l, h) = host();
    with_a_later_program(&l);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (bin, _, _) = paths(&l);
    assert!(
        h.ran(&format!("rm -f {bin}/industry-later")),
        "{:#?}",
        h.calls.borrow()
    );
}

#[test]
fn a_later_program_the_host_has_is_kept_and_put_back() {
    let (_r, l, h) = host();
    with_a_later_program(&l);
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("industry-later"), "old").unwrap();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (bin, _, _) = paths(&l);
    assert!(h.ran(&format!(
        "cp -p {bin}/industry-later {bin}/industry-later.prev"
    )));
    assert!(
        h.ran(&format!(
            "install -m 0755 {bin}/industry-later.prev {bin}/industry-later"
        )),
        "{:#?}",
        h.calls.borrow()
    );
}

/// The stub of a program that is gone is not put in place by this
/// program's own upgrade. On the way back to an older release the name is
/// put in place, since 2.0 carries the program itself. The laptop's program
/// of an older release is put in place neither way.
#[test]
fn a_program_that_is_gone_is_put_in_place_only_on_the_way_back() {
    for (tag, force, put) in [("v9.0.0", false, false), ("v1.0.0", true, true)] {
        let (_r, l, h) = host();
        let (bin, _, _) = paths(&l);
        let new = programs_folder(&l, tag);
        make_owned(&l, Path::new(&new));
        for p in ["industry-wizard", "industry-fleet"] {
            std::fs::write(format!("{new}/{p}"), "new").unwrap();
        }
        run(&h, &l, CURRENT, Some(tag), force, signed, &mut quiet()).unwrap();
        let ran = |p: &str| h.ran(&format!("install -m 0755 {new}/{p} {bin}/{p}"));
        assert_eq!(ran("industry-wizard"), put, "{tag}");
        assert!(!ran("industry-fleet"), "{tag}");
    }
}

/// A host of 2.3 with an `industry-fleet` that a person put there, a
/// `[fleet]` in its settings, and the program's folder with a plan and a
/// lock that a process holds. The upgrade ends, and so does the way back to
/// 2.3, whose release carries the program. The program, the folder and the
/// settings are as they were each time, the units step of this release's
/// program included.
#[test]
fn an_upgrade_and_the_way_back_leave_what_industry_fleet_had() {
    for (current, tag, force) in [("2.3.0", "v9.0.0", false), ("2.4.0", "v2.3.0", true)] {
        let (_r, l, h) = host();
        released(&h, tag);
        let new = programs_folder(&l, tag);
        make_owned(&l, Path::new(&new));
        if force {
            std::fs::write(format!("{new}/industry-fleet"), "of the release").unwrap();
        }
        std::fs::create_dir_all(l.bin()).unwrap();
        std::fs::write(l.bin().join("industry-fleet"), "a person's").unwrap();
        let toml = l.settings().join("industry.toml");
        let mut text = std::fs::read_to_string(&toml).unwrap();
        text.push_str("\n[fleet.acme]\nfactories = [\"acme-web\"]\ntag = \"v0.10.2\"\n");
        std::fs::write(&toml, &text).unwrap();
        let state = l.state("fleet");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("plan.json"), "a plan").unwrap();
        std::fs::write(state.join("fleet.lock"), "a run that has not ended").unwrap();
        let held = std::fs::File::open(state.join("fleet.lock")).unwrap();
        held.lock().unwrap();
        let was = all_of(&state);

        run(&h, &l, current, Some(tag), force, signed, &mut quiet())
            .unwrap_or_else(|e| panic!("{tag}: {e}"));
        // The host's own folder may have the word in its path.
        let root = l.root.display().to_string();
        for c in h.calls.borrow().iter() {
            assert!(!c.replace(&root, "").contains("fleet"), "{tag}: {c}");
        }
        let listed = industry_host::host_programs().unwrap();
        industry_host::init::take_away_left_behind(&l, &listed, &mut quiet());
        let program = std::fs::read_to_string(l.bin().join("industry-fleet")).unwrap();
        assert_eq!(program, "a person's", "{tag}");
        assert_eq!(all_of(&state), was, "{tag}");
        assert_eq!(std::fs::read_to_string(&toml).unwrap(), text, "{tag}");
    }
}

/// A host before an upgrade, in files: `programs` and a skill in place,
/// and the new release of `carried` unpacked in `new`. The release's own
/// skills stand in `new` only when `release_skills` says so: a run the
/// host drives unpacks them itself, and the walk writes no member
/// through a name that exists.
fn in_files(l: &Layout, programs: &[String], new: &Path, carried: &[String], release_skills: bool) {
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in programs {
        std::fs::write(l.bin().join(p), "old").unwrap();
    }
    for p in carried {
        std::fs::create_dir_all(new).unwrap();
        std::fs::write(new.join(p), "new").unwrap();
    }
    let mut sides = vec![(l.skills(), "old")];
    if release_skills {
        sides.push((new.join("skills"), "new"));
    }
    for (dir, text) in sides {
        std::fs::create_dir_all(dir.join("millwright")).unwrap();
        std::fs::write(dir.join("millwright/SKILL.md"), text).unwrap();
    }
}

/// Run an upgrade's command lines for real on the files of a host, the
/// units step as this release's program does it. Every line must work: an
/// upgrade stops at the first that does not.
pub(crate) fn replay(l: &Layout, lines: &[String]) {
    let units = format!("{}/industry init --units-only", l.bin().display());
    for line in lines {
        if *line == units {
            let listed = industry_host::host_programs().unwrap();
            industry_host::init::take_away_left_behind(l, &listed, &mut quiet());
            continue;
        }
        let words: Vec<&str> = line.split(' ').collect();
        if !["cp", "install", "rm", "mv"].contains(&words[0]) {
            continue;
        }
        let out = std::process::Command::new(words[0])
            .args(&words[1..])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{line}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// The host is as [`in_files`] left it: each of `programs` and the skill.
fn as_before(l: &Layout, programs: &[String]) {
    for p in programs {
        let text = std::fs::read_to_string(l.bin().join(p)).unwrap();
        assert_eq!(text, "old", "{p}");
    }
    let skill = l.skills().join("millwright/SKILL.md");
    assert_eq!(std::fs::read_to_string(skill).unwrap(), "old");
}

/// The upgrade from 2.0 is driven by 2.0's program. These are the lines of
/// v2.0.2's `swap`, its units step, which runs this release's program, and
/// its `restore`, in its order, for a check that fails after the units
/// (#2868): a `.prev` the units step took away would stop the way back
/// before the skills.
#[test]
fn an_upgrade_driven_by_2_0_whose_check_fails_puts_the_programs_and_skills_back() {
    let r = testing::TestDir::new("industry-upgrade-2-0");
    let l = Layout::under(&r);
    let of_2_0 = crate::host_release::host_programs_of_2_0();
    let carried: Vec<String> = industry_host::programs()
        .unwrap()
        .into_iter()
        .map(|(p, _)| p.to_owned())
        .collect();
    // Where 2.0 unpacks a release.
    let work = l.home().join("upgrade");
    let new = work.join("new");
    in_files(&l, &of_2_0, &new, &carried, true);
    let (bin, skills, new) = (
        l.bin().display().to_string(),
        l.skills().display().to_string(),
        new.display().to_string(),
    );
    let each = |line: &dyn Fn(&str) -> String| of_2_0.iter().map(|p| line(p)).collect::<Vec<_>>();
    let mut there = each(&|p| format!("cp -p {bin}/{p} {bin}/{p}.prev"));
    there.push(format!("rm -rf {skills}.prev"));
    there.push(format!("cp -a {skills} {skills}.prev"));
    there.extend(each(&|p| format!("install -m 0755 {new}/{p} {bin}/{p}")));
    there.push(format!("rm -rf {skills}"));
    there.push(format!("cp -a {new}/skills {skills}"));
    there.push(format!("{bin}/industry init --units-only"));
    replay(&l, &there);
    assert!(!l.bin().join("industry-wizard").exists(), "the stub stays");
    // The restart of industry-pull.timer may run the units step once more
    // before the check has ended.
    replay(&l, &there[there.len() - 1..]);
    let mut back = each(&|p| format!("install -m 0755 {bin}/{p}.prev {bin}/{p}"));
    back.push(format!("rm -rf {skills}"));
    back.push(format!("cp -a {skills}.prev {skills}"));
    replay(&l, &back);
    as_before(&l, &of_2_0);

    // The same upgrade once its check passes: 2.0 clears its folder, and
    // the next units step leaves nothing of the program that is gone.
    replay(&l, &there);
    replay(&l, &[format!("rm -rf {}", work.display())]);
    replay(&l, &there[there.len() - 1..]);
    for p in ["industry-wizard", "industry-wizard.prev"] {
        assert!(!l.bin().join(p).exists(), "{p} stays on the host");
    }
    assert!(l.bin().join("industry.prev").is_file());
}

/// The same for an upgrade this release's program drives, when the host and
/// the release have a program that the units step takes away.
#[test]
fn an_upgrade_driven_by_this_release_whose_check_fails_puts_them_back_too() {
    let (_r, l, h) = host();
    let programs: Vec<String> = industry_host::host_programs()
        .unwrap()
        .into_iter()
        .chain(["industry-concierge"])
        .map(str::to_owned)
        .collect();
    // The way back to 1.0, whose release stands flat: the judge reads it
    // top-less, and the walk itself unpacks its programs and skills, so
    // only the host's own extra program is pre-made beside what the host
    // already had.
    in_files(
        &l,
        &programs,
        &work(&l).join("new"),
        &["industry-concierge".to_owned()],
        false,
    );
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v1.0.0"), true, signed, &mut quiet()).unwrap_err();
    let calls = h.calls.borrow().clone();
    let at = |line: &str| calls.iter().position(|c| c.starts_with(line)).unwrap();
    let units = format!("{}/industry init --units-only", l.bin().display());
    let last = calls.iter().rposition(|c| *c == units).unwrap();
    assert!(at(&units) < last, "the units step of the way back");
    replay(&l, &calls[at("cp -p ")..last]);
    as_before(&l, &programs);
}

/// The settings with a table this release does not know, as a newer
/// release's settings are when they are merged before the upgrade.
pub(crate) fn with_an_unknown_table(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[from_a_newer_release]\nsetting = 1\n");
    std::fs::write(&toml, text).unwrap();
    assert!(settings::load(&l.settings()).is_err());
}

#[test]
fn settings_this_release_cannot_read_are_judged_by_the_new_release() {
    let (_r, l, h) = host();
    with_an_unknown_table(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("settings check", 1, "");
    let mut said = Vec::new();
    let e = run(
        &h,
        &l,
        CURRENT,
        Some("v9.0.0"),
        false,
        signed,
        &mut |s: &str| {
            said.push(s.to_owned());
        },
    )
    .unwrap_err();
    // The release was read with the ID industry.toml writes and the key, and
    // the new release's check was asked: its answer is what stops the
    // upgrade.
    assert!(!h.2.asked().is_empty(), "the release was downloaded");
    assert_eq!(downloads(&l, "v9.0.0").len(), 3);
    assert!(e.contains("v9.0.0 refuses the settings"), "{e}");
    assert!(
        said.iter()
            .any(|l| l.starts_with("this release cannot read the settings")),
        "{said:#?}"
    );
    // No line tells a person to unset a name the upgrade unsets itself.
    assert!(
        !said
            .iter()
            .any(|l| l.contains("is no longer used") || l.contains("stands in until")),
        "{said:#?}"
    );
}

/// Settings the new release accepts and this one cannot read: this
/// program changes nothing itself, and when the new release's program does
/// not finish what it was handed, the upgrade says so.
#[test]
fn settings_the_new_release_accepts_but_this_one_cannot_read_change_nothing() {
    let (_r, l, h) = host();
    with_an_unknown_table(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("settings check", 0, "");
    h.answer_containing("industry upgrade --continue", 1, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("v9.0.0's own program did not finish the upgrade"),
        "{e}"
    );
    assert!(
        !h.calls.borrow().iter().any(|c| c.contains(".prev")),
        "{:#?}",
        h.calls.borrow()
    );
}

/// The program an upgrade unpacked, where [`run`] hands the rest to it:
/// for a v9.0.0 release, under its one top folder, where the judge reads
/// it.
fn unpacked(l: &Layout) -> std::path::PathBuf {
    work(l).join("new/tehas-industry-v9.0.0/bin/industry")
}

/// The same program of a release that stands flat, at the flat top.
fn unpacked_flat(l: &Layout) -> std::path::PathBuf {
    work(l).join("new/industry")
}

/// The line this release hands the upgrade over with.
fn hand_over_line(l: &Layout) -> String {
    format!("{} upgrade --continue v{CURRENT}", unpacked(l).display())
}

/// Settings only the new release reads (#2337): this release's run checks
/// the release and has the new release's check judge them, then hands the
/// rest to the new release's own program, the one it downloaded, checked
/// and ran for the check, and changes nothing itself. That program then
/// reads the settings and finishes the upgrade: the programs kept as
/// `.prev`, its own put in place, the units, the work folder cleared last.
/// The settings this test gives the second half are read by this code,
/// standing in for the new release, which reads what this one does not.
#[test]
fn settings_only_the_new_release_reads_are_finished_by_its_own_program() {
    let (_r, l, h) = host();
    let toml = l.settings().join("industry.toml");
    let before = std::fs::read_to_string(&toml).unwrap();
    with_an_unknown_table(&l);
    let unreadable = std::fs::read_to_string(&toml).unwrap();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("settings check", 0, "");
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    assert!(
        said.iter().any(|s| s
            == "v9.0.0 reads the settings and this release does not: v9.0.0's own program \
                finishes the upgrade"),
        "{said:#?}"
    );
    let calls = h.calls.borrow().clone();
    let at = |line: &str| calls.iter().position(|c| c.starts_with(line)).expect(line);
    let handed = at(&hand_over_line(&l));
    assert!(at(&format!("{} settings check", unpacked(&l).display())) < handed);
    assert_eq!(
        handed,
        calls.len() - 1,
        "this release did nothing after: {calls:#?}"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.contains(".prev") || c.contains("--units-only")),
        "{calls:#?}"
    );
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), unreadable);
    let bound = h
        .bounds
        .borrow()
        .iter()
        .find(|(line, _)| line.starts_with(&hand_over_line(&l)))
        .map(|(_, b)| *b)
        .expect("the hand-over is a bounded run");
    assert!(bound >= Duration::from_secs(2 * 60 * 60), "{bound:?}");

    // The new release's program, at the path the line ran, with the
    // version the line gave it.
    let line = calls[handed].clone();
    let (program, args) = line.split_once(' ').unwrap();
    let from = args.strip_prefix("upgrade --continue ").unwrap();
    std::fs::create_dir_all(Path::new(program).parent().unwrap()).unwrap();
    std::fs::write(program, "the new release's program").unwrap();
    std::fs::write(&toml, &before).unwrap();
    let h = Host::default();
    h.answer("systemd-creds decrypt", 0, &app_secrets());
    carry_on(&h, &l, Path::new(program), "v9.0.0", from, &mut quiet()).unwrap();
    let bin = l.bin().display().to_string();
    let new = unpacked(&l).parent().unwrap().display().to_string();
    let calls = h.calls.borrow().clone();
    let at = |line: &str| calls.iter().position(|c| c.starts_with(line)).expect(line);
    let kept = at(&format!("cp -p {bin}/industry {bin}/industry.prev"));
    let put = at(&format!("install -m 0755 {new}/industry {bin}/industry"));
    let units = at(&format!("{bin}/industry init --units-only"));
    let cleared = at(&format!("rm -rf {}", work(&l).display()));
    assert!(kept < put && put < units && units < cleared, "{calls:#?}");
    assert!(h.2.asked().is_empty(), "nothing downloaded again");
    assert!(
        !h.ran(&format!("{new}/industry settings check")),
        "{calls:#?}"
    );
    assert!(
        !h.ran(&format!("install -m 0755 {bin}/industry.prev")),
        "no rollback: {calls:#?}"
    );
}

/// A new release's check that refuses the settings this release cannot
/// read hands nothing over: the refusal is said, nothing was changed.
#[test]
fn a_new_release_check_that_fails_hands_nothing_over() {
    let (_r, l, h) = host();
    with_an_unknown_table(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("settings check", 78, "a reason");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("v9.0.0 refuses the settings"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(!h.ran(&hand_over_line(&l)), "{:#?}", h.calls.borrow());
}

/// A release whose signature does not hold is not run at all, for its
/// check or to finish an upgrade.
#[test]
fn a_release_whose_signature_fails_hands_nothing_over() {
    let (_r, l, h) = host();
    with_an_unknown_table(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("settings check", 0, "");
    let unsigned = |_: &Path, _: &str, _: &str| Err("the signature does not hold".to_owned());
    let e = run(
        &h,
        &l,
        CURRENT,
        Some("v9.0.0"),
        false,
        unsigned,
        &mut quiet(),
    )
    .unwrap_err();
    assert!(e.contains("the signature does not hold"), "{e}");
    assert!(
        !h.calls
            .borrow()
            .iter()
            .any(|c| c.starts_with(&unpacked(&l).display().to_string())),
        "{:#?}",
        h.calls.borrow()
    );
}

/// The hand-over's entry is refused anywhere but the program an upgrade
/// unpacked, and with a version that is not one, before it asks anything.
#[test]
fn the_hand_over_entry_is_refused_outside_an_upgrades_work_folder() {
    let (_r, l, h) = host();
    stand_unpack(&l, "v9.0.0");
    let elsewhere = l.home().join("industry");
    std::fs::write(&elsewhere, "a program").unwrap();
    for exe in [elsewhere.as_path(), &l.bin().join("industry")] {
        let e = carry_on(&h, &l, exe, "v9.0.0", "v1.2.3", &mut quiet()).unwrap_err();
        assert!(e.contains("run by an upgrade alone"), "{e}");
        assert!(e.ends_with("nothing was changed"), "{e}");
    }
    let e = carry_on(&h, &l, &unpacked(&l), "v9.0.0", "1.2", &mut quiet()).unwrap_err();
    assert!(e.contains("is not a version"), "{e}");
    assert!(e.ends_with("nothing was changed"), "{e}");
    assert!(h.calls.borrow().is_empty(), "{:#?}", h.calls.borrow());
}

/// A handed-over upgrade whose check fails puts the old programs back, as
/// any upgrade does. The release put back cannot read these settings, so
/// its units do not come back: the error says what the host is left with
/// and the two ways out.
#[test]
fn a_handed_over_upgrade_that_fails_its_check_puts_the_old_programs_back() {
    let (_r, l, h) = host();
    stand_unpack(&l, "v9.0.0");
    let bin = l.bin().display().to_string();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let units = format!("{bin}/industry init --units-only");
    h.answer(&units, 78, "");
    h.until(
        &format!("install -m 0755 {bin}/industry.prev"),
        &units,
        0,
        "",
    );
    let e = carry_on(&h, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut quiet()).unwrap_err();
    let calls = h.calls.borrow().clone();
    let at = |line: &str| calls.iter().position(|c| c == line).expect(line);
    let back = at(&format!(
        "install -m 0755 {bin}/industry.prev {bin}/industry.new"
    ));
    assert!(at(&units) < back, "{calls:#?}");
    assert!(calls.iter().rposition(|c| c == &units).unwrap() > back);
    let (first, rest) = e.split_once('\n').expect(&e);
    assert!(first.contains("industry-loop.service"), "{e}");
    assert!(rest.contains("v1.2.3 is back in place, but its units did not come back"));
    assert!(
        rest.contains(&format!(
            "v1.2.3 cannot read the settings in {}, which only v9.0.0 reads",
            l.settings().display()
        )),
        "{e}"
    );
    assert!(rest.contains("sudo industry init --units-only"), "{e}");
}

/// An upgrade handed over with a `[[skills]]` repository set passes the
/// fetch and reaches the swap: the pinned program is stood up through
/// the checks of `place_program` before the reading, and the read rides
/// the eye of the asking.
#[test]
fn a_carried_on_upgrade_with_a_skills_repository_places_the_program_before_the_fetch() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    stand_unpack(&l, "v9.0.0");
    let mut said = Vec::new();
    carry_on(&h, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut |s: &str| {
        said.push(s.to_owned())
    })
    .unwrap();
    // The hidden repository was read by the eye that holds the one
    // files token of it alone, and the placing of the pinned program
    // was asked before the reading.
    assert!(
        h.1.read_as_files("acme/skills") >= 2,
        "the tag and the tarball"
    );
    let placed = said
        .iter()
        .position(|s| {
            s.contains("no adapter files here yet") || s.contains("pinned adapter program")
        })
        .unwrap_or_else(|| panic!("the pinned program was never asked of: {said:#?}"));
    let fetch = said
        .iter()
        .position(|s| s.starts_with("fetch the skills of acme/skills at"))
        .expect("the fetch asked of the repository");
    assert!(placed < fetch, "{said:#?}");
    // And it reached the swap: the skills copied, the new program put.
    let (bin, skills, new) = paths(&l);
    let repo = work(&l).join("repos/0/skills").display().to_string();
    assert!(h.ran(&format!("install -m 0755 {new}/industry {bin}/industry")));
    assert!(h.ran(&format!("cp -a {repo}/deploy {skills}/deploy")));
    assert!(h.ran(&format!(
        "install -m 0644 {} {skills}/REPOS",
        work(&l).join("REPOS").display()
    )));
}

/// A handed-over upgrade runs beside the release before it, which gives no
/// token for a private repository: the refusal says the way round it, and an
/// upgrade that was not handed over does not.
#[test]
fn a_carried_on_upgrade_that_cannot_read_a_skills_repository_says_the_way_round() {
    let way = "take its [[skills]] entry out of industry.toml, upgrade, put it back";
    for handed in [true, false] {
        let (_r, l, h) = host();
        with_skills_repo(&l, &h);
        h.1.fail(
            "acme/skills",
            Op::CodeHost(CodeHostOp::Facts),
            Fault::Forbidden,
        );
        let e = if handed {
            stand_unpack(&l, "v9.0.0");
            carry_on(&h, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut quiet())
        } else {
            run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet())
        }
        .unwrap_err();
        assert!(e.contains("acme/skills"), "{e}");
        assert_eq!(e.contains(way), handed, "{e}");
        let again = "run sudo industry upgrade --version v9.0.0, which puts v9.0.0 in place again";
        assert_eq!(e.contains(again), handed, "{e}");
        assert!(e.ends_with("nothing was changed"), "{e}");
        nothing_changed(&h, &l);
    }
}

/// The hex of the SHA-256 of `bytes`: what a pin holds a member to.
fn sha(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The member names of the pin this program carries, as a tar carries
/// them and as `place_program` reads them.
fn member_names() -> Vec<String> {
    industry_host::adapter::parse_pin(industry_host::adapter::ADAPTER_PIN)
        .unwrap()
        .files
        .keys()
        .cloned()
        .collect()
}

/// An uncompressed adapter tar: each name of `members` as a plain file
/// with its bytes, the way the pack writes the release's one tar.
fn adapter_tar(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, body) in members {
        let mut header = tar::Header::new_ustar();
        header.set_size(body.len() as u64);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(0o755);
        header.set_mtime(0);
        b.append_data(&mut header, name, *body).unwrap();
    }
    b.into_inner().unwrap()
}

/// The placing reads the release's own tar at `new/` through its
/// argument and never writes the programs folder: a tar whose bytes are
/// wrong for the pin refuses the run with the pinning's own words, and
/// the tar the host's install put beside the programs stands byte for
/// byte, nothing copied over it and none taken away.
#[test]
fn a_bad_tar_at_new_refuses_the_run_and_leaves_the_programs_tar() {
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    // The flat shape of a 2.1 hand: the program and the one tar at the
    // top, which is where the placing reads a tar from.
    stand_unpack(&l, "v1.0.0");
    std::fs::create_dir_all(l.bin()).unwrap();
    let at = l.bin().join(industry_host::adapter::ADAPTER_FILES);
    std::fs::write(&at, "the installed release's own tar").unwrap();
    let before = sha(&std::fs::read(&at).unwrap());
    let names = member_names();
    let wrong: Vec<(&str, &[u8])> = names
        .iter()
        .map(|n| (n.as_str(), b"wrong for the pin" as &[u8]))
        .collect();
    std::fs::write(
        work(&l)
            .join("new")
            .join(industry_host::adapter::ADAPTER_FILES),
        adapter_tar(&wrong),
    )
    .unwrap();
    let e = carry_on(&h, &l, &unpacked_flat(&l), "v9.0.0", "v1.2.3", &mut quiet()).unwrap_err();
    assert!(e.contains("its hash is not the pin's"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(!e.contains("no adapter files here yet"), "{e}");
    assert_eq!(
        sha(&std::fs::read(&at).unwrap()),
        before,
        "the installed tar moved"
    );
}

/// The placing answers a tar file through its argument and stands the
/// pinned folder through its checks: each member hashed on the copy that
/// will run, the folder left when it answers the pin again. A run whose
/// fetch is refused leaves no pinned folder standing, for none stood
/// before it asked. The pin this program carries names the real
/// release's bytes, so the good tar is stood up at the placing's own
/// seam over a pin of the law, the way the front's laws stand theirs;
/// the refusal of the fetch runs whole through the carry-on.
#[test]
fn a_good_tar_stands_the_pinned_folder_and_a_refused_fetch_leaves_none_standing() {
    let d = testing::TestDir::new("industry-upgrade-placing");
    let l = Layout::under(&d);
    let names = member_names();
    let bodies: Vec<(&str, &[u8])> = names
        .iter()
        .map(|n| (n.as_str(), b"the member" as &[u8]))
        .collect();
    let mut pin_text = "tag v9.9.9\n".to_owned();
    for (name, body) in &bodies {
        pin_text.push_str(&format!("file {} libexec/{name}\n", sha(body)));
    }
    let pin = industry_host::adapter::parse_pin(&pin_text).unwrap();
    let tar = work(&l)
        .join("new")
        .join(industry_host::adapter::ADAPTER_FILES);
    std::fs::create_dir_all(tar.parent().unwrap()).unwrap();
    std::fs::write(&tar, adapter_tar(&bodies)).unwrap();
    let mut said = Vec::new();
    let made = industry_host::adapter::place_program(&l, &pin, Some(&tar), None, &mut |s: &str| {
        said.push(s.to_owned())
    })
    .unwrap();
    assert!(made, "the folder was made anew");
    assert!(
        said.iter()
            .any(|s| s.contains("the pinned adapter program, hashed where it runs")),
        "{said:?}"
    );
    let dir = industry_host::adapter::program_dir(&l, &pin.tag);
    assert!(
        industry_host::adapter::folder_holds(&dir, &pin),
        "the standing folder does not answer the pin"
    );
    // Asked again, the folder is left as it stands: nothing was made.
    assert!(
        !industry_host::adapter::place_program(&l, &pin, Some(&tar), None, &mut |_| {}).unwrap(),
        "a standing folder was made over"
    );
    // The refusal laid on the asking: the run is refused and no pinned
    // folder stands, for the folder did not stand before the run.
    let (_r, l, h) = host();
    with_skills_repo(&l, &h);
    stand_unpack(&l, "v9.0.0");
    h.1.fail(
        "acme/skills",
        Op::CodeHost(CodeHostOp::Facts),
        Fault::Forbidden,
    );
    let e = carry_on(&h, &l, &unpacked(&l), "v9.0.0", "v1.2.3", &mut quiet()).unwrap_err();
    assert!(e.contains("acme/skills"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    let carried = industry_host::adapter::parse_pin(industry_host::adapter::ADAPTER_PIN).unwrap();
    assert!(
        !industry_host::adapter::program_dir(&l, &carried.tag).exists(),
        "a folder the run did not stand was left"
    );
}

/// Each adapter host runs its program as a user of its own, so the folders the
/// program is put in are open to all whatever the umask of root's shell.
#[test]
fn the_pinned_folder_is_open_under_a_strict_umask() {
    use std::os::unix::fs::PermissionsExt;
    if !testing::under_umask(
        "077",
        "host_upgrade::the_pinned_folder_is_open_under_a_strict_umask",
    ) {
        return;
    }
    let d = testing::TestDir::new("industry-placing-umask");
    let l = Layout::under(&d);
    let names = member_names();
    let bodies: Vec<(&str, &[u8])> = names
        .iter()
        .map(|n| (n.as_str(), b"the member" as &[u8]))
        .collect();
    let mut pin_text = "tag v9.9.9\n".to_owned();
    for (name, body) in &bodies {
        pin_text.push_str(&format!("file {} libexec/{name}\n", sha(body)));
    }
    let pin = industry_host::adapter::parse_pin(&pin_text).unwrap();
    let tar = d.join("adapter.tar");
    std::fs::write(&tar, adapter_tar(&bodies)).unwrap();
    industry_host::adapter::place_program(&l, &pin, Some(&tar), None, &mut |_| {}).unwrap();
    let dir = industry_host::adapter::program_dir(&l, &pin.tag);
    let above = [dir.as_path(), dir.parent().unwrap()];
    let members = names.iter().map(|n| dir.join(n));
    let closed: Vec<_> = members
        .flat_map(|m| [m.parent().unwrap().to_owned(), m])
        .chain(above.map(Path::to_owned))
        .filter(|at| std::fs::metadata(at).unwrap().permissions().mode() & 0o004 == 0)
        .collect();
    assert!(closed.is_empty(), "closed to others: {closed:?}");
}

/// What an upgrade to `tag` said, to the error or the end.
fn said_by(h: &Host, l: &Layout, tag: &str) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let done = run(h, l, CURRENT, Some(tag), false, signed, &mut |s: &str| {
        said.push(s.to_owned());
    });
    (done, said)
}

/// The factory's instance.env with a setting under millwright's name before
/// the rename, which tehas 2.0 refuses and the rewrite takes out; its text
/// before. A key 1.0 accepted and 2.0 ignores is no such vehicle: the
/// rewrite leaves it.
fn with_an_old_millwright_name(l: &Layout) -> String {
    let env = l.settings().join("factories/acme-web/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(&env, format!("{text}TEHAS_FIXER_LOGIN=acme-millwright\n")).unwrap();
    text
}

#[test]
fn an_upgrade_rewrites_a_1_0_configuration_once_its_gates_pass() {
    let (_r, l, h) = host();
    let text = with_an_old_millwright_name(&l);
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    let at = said
        .iter()
        .position(|s| {
            s.starts_with(
                "settings rewritten: factories/acme-web/instance.env: TEHAS_FIXER_LOGIN dropped",
            )
        })
        .unwrap_or_else(|| panic!("{said:#?}"));
    assert!(
        said[at + 1].contains("now differs from its repository"),
        "{said:#?}"
    );
    assert!(
        said[..at].iter().any(|s| s.starts_with("download v9.0.0")),
        "the rewrite comes after the download: {said:#?}"
    );
    assert_eq!(
        std::fs::read_to_string(l.settings().join("factories/acme-web/instance.env")).unwrap(),
        text
    );
    // The new release judged the rewritten copy, not the checkout.
    let checked = h
        .calls
        .borrow()
        .iter()
        .find(|c| c.contains("settings check --repo"))
        .cloned()
        .unwrap();
    assert!(
        checked.contains(&format!(
            "--repo {}",
            l.upgrade().join("settings").display()
        )),
        "{checked}"
    );
}

#[test]
fn a_refused_upgrade_leaves_the_settings_and_the_secrets_as_they_were() {
    let (_r, l, h) = host();
    with_an_old_millwright_name(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("GH_CYCLE_TOKEN=old\n{}", app_secrets()),
    );
    let toml = l.settings().join("factories/acme-web/instance.env");
    let before = std::fs::read_to_string(&toml).unwrap();
    let (done, said) = said_by(&h, &l, "v0.0.1");
    assert!(done.unwrap_err().contains("not newer"));
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), before);
    assert!(
        !said
            .iter()
            .any(|s| s.contains("rewritten") || s.contains("unset")),
        "{said:#?}"
    );
    assert!(!l.upgrade().join("settings").exists(), "the copy goes");

    h.answer_containing("settings check", 78, "");
    let (done, _) = said_by(&h, &l, "v9.0.0");
    assert!(done.unwrap_err().contains("refuses the settings"));
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), before);
}

#[test]
fn an_upgrade_says_when_there_is_nothing_to_rewrite() {
    let (_r, l, h) = host();
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    assert!(
        said.iter().any(
            |s| s == "the settings and secrets are in the 2.0 form already: nothing to rewrite"
        ),
        "{said:#?}"
    );
    assert!(
        !said.iter().any(|s| s.starts_with("settings rewritten")),
        "{said:#?}"
    );
}

#[test]
fn an_upgrade_unsets_the_cycle_token() {
    let (_r, l, h) = host();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("GH_CYCLE_TOKEN=old\n{}", app_secrets()),
    );
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    assert!(
        said.iter().any(|s| s.starts_with("GH_CYCLE_TOKEN unset: ")),
        "{said:#?}"
    );
    assert!(
        said.iter()
            .any(|s| s == "GH_CYCLE_TOKEN removed from industry.env"),
        "{said:#?}"
    );
    // Not told to a person to unset as well.
    assert!(
        !said
            .iter()
            .any(|s| s.starts_with("GH_CYCLE_TOKEN is no longer used")),
        "{said:#?}"
    );
}

/// A secret under the workshop's names before the renames is unset from the
/// shared layer and each factory's, after the gates, as the cycle token is.
#[test]
fn an_upgrade_unsets_the_workshops_old_secret_names() {
    let (_r, l, h) = host();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!(
            "INDUSTRY_FOREMAN_APP_KEY=old\nINDUSTRY_CHAT_APP_KEY=older\n{}",
            app_secrets()
        ),
    );
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    for old in ["INDUSTRY_FOREMAN_APP_KEY", "INDUSTRY_CHAT_APP_KEY"] {
        assert!(
            said.iter()
                .any(|s| s.starts_with(&format!("{old} unset: "))),
            "{old}: {said:#?}"
        );
        for layer in ["industry.env", "acme-web.env"] {
            assert!(
                said.iter()
                    .any(|s| *s == format!("{old} removed from {layer}")),
                "{old} in {layer}: {said:#?}"
            );
        }
    }
}

/// The per-role apps' secrets and millwright's token are unset from the
/// shared layer and each factory's, after the gates, as the cycle token is.
#[test]
fn an_upgrade_unsets_the_per_role_apps_secrets() {
    let old = [
        "INDUSTRY_GITHUB_APP_INSTALLATION",
        "INDUSTRY_WORKSHOP_CLIENT_SECRET",
        "INDUSTRY_OAUTH_CLIENT_SECRET",
        "INDUSTRY_MILLWRIGHT_TOKEN",
    ];
    let (_r, l, h) = host();
    let layer: String = old.iter().map(|n| format!("{n}=old\n")).collect();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("{layer}{}", app_secrets()),
    );
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    for name in old {
        assert!(
            said.iter()
                .any(|s| s.starts_with(&format!("{name} unset: "))),
            "{name}: {said:#?}"
        );
        for layer in ["industry.env", "acme-web.env"] {
            assert!(
                said.iter()
                    .any(|s| *s == format!("{name} removed from {layer}")),
                "{name} in {layer}: {said:#?}"
            );
        }
    }
}

/// 1.0's `[[app]]` stays in industry.toml, which 2.0 ignores, and its deploy
/// token is unset from every layer: the shared one, industry's own, each
/// factory's and the app's own, where 1.0 told an operator to set it.
#[test]
fn an_upgrade_keeps_the_apps_and_unsets_their_deploy_token() {
    let (_r, l, h) = host();
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = format!(
        "{text}\n[[app]]\nname = \"billing\"\nrepo = \"acme/billing\"\n\
         factory = \"acme-web\"\nschema_floor = 3\n"
    );
    std::fs::write(&toml, &text).unwrap();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_DEPLOY_TOKEN=old\n{}", app_secrets()),
    );
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    assert!(
        !said.iter().any(|s| s.starts_with("settings rewritten")),
        "{said:#?}"
    );
    assert!(
        said.iter()
            .any(|s| s.starts_with("INDUSTRY_DEPLOY_TOKEN unset: ")),
        "{said:#?}"
    );
    for layer in [
        "industry.env",
        "millwright.env",
        "concierge.env",
        "acme-web.env",
        "billing.env",
    ] {
        assert!(
            said.iter()
                .any(|s| *s == format!("INDUSTRY_DEPLOY_TOKEN removed from {layer}")),
            "{layer}: {said:#?}"
        );
    }
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), text);
}

#[test]
fn a_rewrite_that_stops_part_way_says_what_it_did() {
    let (_r, l, h) = host();
    with_an_old_millwright_name(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("GH_CYCLE_TOKEN=old\n{}", app_secrets()),
    );
    h.answer("systemd-creds encrypt", 1, "");
    let (done, _) = said_by(&h, &l, "v9.0.0");
    let e = done.unwrap_err();
    assert!(e.contains("the rewrite stopped part way"), "{e}");
    assert!(e.contains("done factories/acme-web/instance.env"), "{e}");
    assert!(e.contains("not done industry.env"), "{e}");
    assert!(!e.contains("nothing was changed"), "{e}");
    assert!(
        !std::fs::read_to_string(l.settings().join("factories/acme-web/instance.env"))
            .unwrap()
            .contains("TEHAS_FIXER_LOGIN")
    );
}

#[test]
fn settings_the_rewrite_cannot_read_stop_the_upgrade_before_anything() {
    let (_r, l, h) = host();
    std::fs::write(l.settings().join("industry.toml"), "[disk\n").unwrap();
    let (done, said) = said_by(&h, &l, "v9.0.0");
    let e = done.unwrap_err();
    assert!(
        e.contains("industry.toml: ") && e.contains("nothing was changed"),
        "{e}"
    );
    assert!(said.is_empty(), "{said:#?}");
    assert!(h.calls.borrow().is_empty(), "{:#?}", h.calls.borrow());
    assert_eq!(h.1.sent(), 0);
}

/// A link in the settings checkout, the industry user's, to a file only
/// root may read stops the upgrade before anything is asked of the host:
/// root reads the checkout only by copying it into its own folder, and
/// the copy follows no link. Nothing of the file is read, and the copy
/// goes.
#[test]
fn a_link_in_the_settings_stops_the_upgrade_and_is_not_followed() {
    let (_r, l, h) = host();
    let secret = l.root.join("etc/roots-alone");
    std::fs::create_dir_all(secret.parent().unwrap()).unwrap();
    std::fs::write(&secret, "TEHAS_ROOTS_ALONE=1\n").unwrap();
    std::os::unix::fs::symlink(&secret, l.settings().join("factories/acme-web/notes.env")).unwrap();
    let (done, said) = said_by(&h, &l, "v9.0.0");
    let e = done.unwrap_err();
    assert!(
        e.contains(
            "factories/acme-web/notes.env is a symbolic link: the settings are copied \
             without following one"
        ) && e.contains("nothing was changed"),
        "{e}"
    );
    assert!(said.is_empty(), "{said:#?}");
    assert!(h.calls.borrow().is_empty(), "{:#?}", h.calls.borrow());
    assert!(!l.upgrade().join("settings").exists(), "the copy goes");
}

/// Settings only the new release reads, the new release's check passing:
/// what [`run`] hands over to, as the hand-over tests set it up.
fn handed_over_host() -> (testing::TestDir, Layout, Host) {
    let (r, l, h) = host();
    with_an_unknown_table(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("settings check", 0, "");
    (r, l, h)
}

/// The project a run is given goes with the hand-over (#2337). This
/// release cannot read `[backend] project`, so a `--project` given to it is
/// the only project it knows, and the new release's program asks that
/// project's machines too. With no project, none is named.
#[test]
fn the_hand_over_takes_the_project_of_the_run() {
    let (_r, l, h) = handed_over_host();
    h.on_project("industry-p");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let handed: Vec<String> = h
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with(&hand_over_line(&l)))
        .cloned()
        .collect();
    assert_eq!(
        handed,
        vec![format!("{} --project industry-p", hand_over_line(&l))]
    );

    let (_r, l, h) = handed_over_host();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(
        h.calls.borrow().iter().any(|c| c == &hand_over_line(&l)),
        "{:#?}",
        h.calls.borrow()
    );
}

/// A hand-over ended at its bound may have been ended anywhere, its swap
/// and its rollback too: the words say the host may be half swapped and
/// how to finish, not only that it did not finish.
#[test]
fn a_hand_over_ended_at_its_bound_says_the_host_may_be_half_swapped() {
    let (_r, l, h) = handed_over_host();
    h.times_out(&hand_over_line(&l));
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("v9.0.0's own program did not finish the upgrade within 4 hours and was ended"),
        "{e}"
    );
    assert!(
        e.contains(&format!(
            "the host may be half swapped: some programs in {} may be v9.0.0's and others \
             v{CURRENT}'s, with what was there before kept beside them as .prev",
            l.bin().display()
        )),
        "{e}"
    );
    assert!(
        e.contains("if industry-upgrade-workshop.service is still running, wait for it"),
        "{e}"
    );
    assert!(
        e.contains("then run sudo industry upgrade --version v9.0.0 --force"),
        "{e}"
    );
    assert!(e.contains("sudo industry doctor"), "{e}");
    assert!(!e.contains("nothing was changed"), "{e}");
}

/// The release is downloaded and unpacked, and the settings copied for
/// its check, in a folder of root's alone, not in the industry user's
/// home, where that user could rename the folder and put another program
/// at the path root runs.
#[test]
fn the_release_is_unpacked_in_a_folder_of_roots_alone() {
    use std::os::unix::fs::PermissionsExt;
    let (_r, l, h) = host();
    h.answer_containing("settings check", 78, "a reason");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("v9.0.0 refuses the settings"), "{e}");
    assert!(!work(&l).starts_with(l.home()), "{}", work(&l).display());
    let new = work(&l).join("new");
    let calls = h.calls.borrow().clone();
    let at = |line: &str| calls.iter().position(|c| c == line).expect(line);
    let made = at(&format!("install -d -m 0700 {}", new.display()));
    // The unpack is the host's own walk over the verified tarball, not a
    // root-run tar: no tar line stands anywhere, and the program the
    // walk wrote really stands under the top folder, in the folder of
    // root's alone that its check then ran from.
    assert!(
        !calls.iter().any(|c| c.starts_with("tar ")),
        "a root-run tar: {calls:#?}"
    );
    let checked = at(&format!(
        "{} settings check --repo {}",
        unpacked(&l).display(),
        l.upgrade().join("settings").display()
    ));
    assert!(made < checked, "{calls:#?}");
    assert!(unpacked(&l).is_file(), "the walk wrote no program");
    let home = l.home().display().to_string();
    assert!(
        !calls.iter().any(|c| c.contains(&format!("{home}/upgrade"))),
        "{calls:#?}"
    );
    let mode = std::fs::metadata(l.upgrade()).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "{mode:o}");
}

/// Root runs no program from a path another user could change: a folder
/// on the way that others can write, a program others can write, or a
/// link put in the program's way stops the upgrade before the program
/// runs, with nothing changed.
#[test]
fn a_program_another_user_could_change_is_not_run() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path, m: u32| {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    };
    let refused = |l: &Layout, h: &Host, at: &Path, why: &str| {
        let (done, _) = said_by(h, l, "v9.0.0");
        let e = done.unwrap_err();
        assert!(
            e.contains(&format!(
                "{} {why}: root runs no program another user could change or move; \
                 nothing was changed",
                at.display()
            )),
            "{e}"
        );
        let calls = h.calls.borrow();
        let program = unpacked(l).display().to_string();
        assert!(
            !calls
                .iter()
                .any(|c| c.starts_with(&program) || c.contains(".prev")),
            "{calls:#?}"
        );
    };

    let (_r, l, h) = host();
    mode(&work(&l), 0o777);
    refused(&l, &h, &work(&l), "can be written by others than root");

    let (_r, l, h) = host();
    let lib = l.root.join("var/lib");
    mode(&lib, 0o775);
    refused(&l, &h, &lib, "can be written by others than root");

    // The walk writes each member itself at 0755 or 0644, so the program
    // cannot stand group-writable on a run of this release; the folder it is
    // put into can, and stands refused: a user who could write the
    // folder could move the program before root runs it.
    let (_r, l, h) = host();
    let top = work(&l).join("new/tehas-industry-v9.0.0");
    let progs = top.join("bin");
    std::fs::create_dir_all(&progs).unwrap();
    mode(&top, 0o755);
    mode(&progs, 0o775);
    refused(&l, &h, &progs, "can be written by others than root");

    let (_r, l, h) = host();
    let new = work(&l).join("new");
    let elsewhere = l.home().join("new");
    std::fs::rename(&new, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &new).unwrap();
    refused(&l, &h, &new, "is a link");
}

/// The judge admits the hand-over's program by the folder, not by a
/// guess: the new-shape program stands at `new/<top>/bin/industry` and
/// the entry admits it there, so a new-shape run rides the same entry as
/// the flat hand of a 2.1 host.
#[test]
fn the_hand_over_entry_admits_the_program_under_the_top_folder() {
    let (_r, l, h) = host();
    let new = work(&l).join("new");
    let _ = std::fs::remove_file(new.join("industry"));
    let exe = new
        .join("tehas-industry-v9.0.0")
        .join("bin")
        .join("industry");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, "the new release's program").unwrap();
    carry_on(&h, &l, &exe, "v9.0.0", "v1.2.3", &mut quiet())
        .unwrap_or_else(|e| panic!("the entry refused the program under the top: {e}"));
}

/// A work folder where both shapes stand at once is refused by name
/// before the entry reads anything.
#[test]
fn the_hand_over_refuses_a_work_folder_holding_both_shapes_by_name() {
    let (_r, l, h) = host();
    let new = work(&l).join("new");
    // The flat top's regular file and the top folder's program, both.
    std::fs::create_dir_all(&new).unwrap();
    std::fs::write(unpacked_flat(&l), "x").unwrap();
    let both = new
        .join("tehas-industry-v9.0.0")
        .join("bin")
        .join("industry");
    std::fs::create_dir_all(both.parent().unwrap()).unwrap();
    std::fs::write(&both, "x").unwrap();
    let e = carry_on(&h, &l, &unpacked_flat(&l), "v9.0.0", "v1.2.3", &mut quiet()).unwrap_err();
    assert!(e.contains("both"), "{e}");
    assert!(e.contains("industry"), "{e}");
    assert!(e.contains("tehas-industry-v9.0.0"), "{e}");
    assert!(
        e.ends_with("nothing was changed") || !e.contains("run by an upgrade"),
        "{e}"
    );
}

/// A work folder that answers neither shape is refused by name, naming
/// the two places the judge weighed.
#[test]
fn the_hand_over_refuses_a_work_folder_holding_neither_shape_by_name() {
    let (_r, l, h) = host();
    let new = work(&l).join("new");
    let _ = std::fs::remove_file(new.join("industry"));
    let e = carry_on(
        &h,
        &l,
        &new.join("industry"),
        "v9.0.0",
        "v1.2.3",
        &mut quiet(),
    )
    .unwrap_err();
    assert!(e.contains("neither"), "{e}");
    assert!(e.contains("tehas-industry-v9.0.0/bin/industry"), "{e}");
    assert!(e.contains("industry"), "{e}");
    assert!(!e.contains("run by an upgrade alone"), "{e}");
}

/// The host unpacks a new-shape release through the walk itself: every
/// member stands on the disk under the one top folder, the programs in
/// its `bin` and the skill under `skills`, the folders 0755 and the
/// programs 0755 of their own making, as the tar holds them, so the
/// release's program can run its check, no flat `new/industry` beside them.
/// The swap reads the programs from under the top folder.
#[test]
fn the_new_shape_stands_its_members_under_the_one_top_folder() {
    use std::os::unix::fs::PermissionsExt;
    let (_r, l, h) = host();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let new = work(&l).join("new");
    let top = new.join("tehas-industry-v9.0.0");
    for p in industry_host::host_programs().unwrap() {
        let at = top.join("bin").join(p);
        let m = std::fs::symlink_metadata(&at).unwrap();
        assert!(m.is_file(), "{at:?} is not a regular file");
        assert_eq!(m.permissions().mode() & 0o777, 0o755, "{at:?}");
    }
    assert!(top.join("skills/millwright/SKILL.md").is_file());
    assert!(
        !new.join("industry").exists(),
        "a flat program stands beside the top folder"
    );
    for dir in [&top, &top.join("bin"), &top.join("skills")] {
        let m = std::fs::symlink_metadata(dir).unwrap();
        assert_eq!(m.permissions().mode() & 0o777, 0o755, "{dir:?}");
    }
    let (bin, skills, progs) = paths(&l);
    assert!(
        h.ran(&format!("install -m 0755 {progs}/industry {bin}/industry")),
        "{:#?}",
        h.calls.borrow()
    );
    assert!(h.ran(&format!("cp -a {} {skills}", release_skills_folder(&l))));
}

/// The release's members with its programs as a script that runs, and
/// with `extra` files beside its skill, each at the mode its tar header
/// gives.
fn runnable_release(tag: &str, extra: &[(&str, u32)]) -> Vec<u8> {
    let script = b"#!/bin/sh\necho the own check of the release ran\n".to_vec();
    let mut made: Vec<(String, Vec<u8>, u32)> = release_members(tag)
        .into_iter()
        .map(|(n, b, m)| {
            if m == 0o755 {
                (n, script.clone(), m)
            } else {
                (n, b, m)
            }
        })
        .collect();
    let top = provision::layout::top_folder(tag);
    for (name, mode) in extra {
        made.push((
            format!("{top}/skills/millwright/{name}"),
            b"a member".to_vec(),
            *mode,
        ));
    }
    let members: Vec<(&str, &[u8], u32)> = made
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    common::release_tar(&members)
}

/// A release whose program the tarball holds at 0755 has that program
/// run for its settings check from where the upgrade unpacked it: the
/// unpack keeps its execute bits, so the very file the upgrade asks runs.
/// Unpacked at 0644, root's run of it ended in `Permission denied` and
/// the upgrade, to any release, stopped there.
#[test]
fn the_program_the_release_holds_at_0755_runs_its_settings_check_from_the_unpack() {
    let (_r, l, h) = host();
    release_package_bytes(&h, "v9.0.0", &runnable_release("v9.0.0", &[]));
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let program = unpacked(&l).display().to_string();
    let asked = h
        .calls
        .borrow()
        .iter()
        .find(|c| c.starts_with(&format!("{program} settings check")))
        .cloned()
        .unwrap_or_else(|| panic!("the check was not asked of {program}: {:#?}", h.calls));
    let args: Vec<&str> = asked[program.len()..].split_whitespace().collect();
    let ran = std::process::Command::new(&program)
        .args(&args)
        .output()
        .unwrap_or_else(|e| panic!("{program} did not run: {e}"));
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "the own check of the release ran\n"
    );
}

/// An unpacked file keeps the execute bits its header gives and nothing
/// more: a member at 0644 stays 0644, and one at 4755 or 0777 comes out
/// 0755, never setuid, setgid or sticky, never written by the group or
/// others.
#[test]
fn an_unpacked_file_keeps_its_execute_bits_and_no_other_bit_it_is_given() {
    use std::os::unix::fs::PermissionsExt;
    let (_r, l, h) = host();
    let given = [
        ("plain", 0o644, 0o644),
        ("setuid", 0o4755, 0o755),
        ("open", 0o777, 0o755),
        ("all", 0o7777, 0o755),
        ("group-run", 0o654, 0o755),
    ];
    let extra: Vec<(&str, u32)> = given.iter().map(|(n, m, _)| (*n, *m)).collect();
    release_package_bytes(&h, "v9.0.0", &runnable_release("v9.0.0", &extra));
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let skill = work(&l).join("new/tehas-industry-v9.0.0/skills/millwright");
    for (name, from, to) in given {
        let m = std::fs::symlink_metadata(skill.join(name)).unwrap();
        assert_eq!(
            m.permissions().mode() & 0o7777,
            to,
            "{name}, given {from:o} in the tar"
        );
    }
    let m = std::fs::symlink_metadata(unpacked(&l)).unwrap();
    assert_eq!(m.permissions().mode() & 0o7777, 0o755);
}

/// The way back to a flat tag walks its release top-less: the programs
/// stand at the top of `new` themselves, no top folder is made, and the
/// swap reads them from there.
#[test]
fn the_back_run_to_a_flat_tag_walks_it_top_less() {
    let (_r, l, h) = host();
    run(&h, &l, CURRENT, Some("v1.0.0"), true, signed, &mut quiet()).unwrap();
    let new = work(&l).join("new");
    for p in industry_host::host_programs().unwrap() {
        assert!(new.join(p).is_file(), "{p}");
    }
    assert!(new.join("skills/millwright/SKILL.md").is_file());
    assert!(
        !new.join("tehas-industry-v1.0.0").exists(),
        "a top folder stands under a flat walk"
    );
    let bin = l.bin().display().to_string();
    let progs = programs_folder(&l, "v1.0.0");
    assert!(
        h.ran(&format!("install -m 0755 {progs}/industry {bin}/industry")),
        "{:#?}",
        h.calls.borrow()
    );
}

/// The walk writes each member as it is read and holds no name twice:
/// a file that stands where a member is written stops the run with the
/// unpacking's own words, the file untouched, and nothing else changed.
#[test]
fn the_walk_writes_no_member_through_a_name_that_exists() {
    let (_r, l, h) = host();
    let at = work(&l).join("new/tehas-industry-v9.0.0/bin/industry-gateway");
    make_owned(&l, at.parent().unwrap());
    std::fs::write(&at, "a file left by another").unwrap();
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("stands already: the release writes no member through a name that exists"),
        "{e}"
    );
    assert!(e.ends_with("nothing was changed"), "{e}");
    assert!(
        !h.calls.borrow().iter().any(|c| c.contains(".prev")),
        "a keep ran: {:#?}",
        h.calls.borrow()
    );
    assert_eq!(
        std::fs::read_to_string(&at).unwrap(),
        "a file left by another"
    );
}

/// The tarball is opened only after the sum and the signature have
/// answered for it: bytes that are no gzip tarball are refused with the
/// walk's own words, no member written and nothing changed.
#[test]
fn a_tarball_that_is_not_a_gzip_tarball_is_refused_after_the_checks() {
    let (_r, l, h) = host();
    release_package_bytes(&h, "v9.0.0", b"not a tarball at all");
    let verified = std::cell::Cell::new(false);
    let verify = |_: &Path, _: &str, _: &str| {
        verified.set(true);
        Ok(())
    };
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, verify, &mut quiet()).unwrap_err();
    assert!(verified.get(), "the tarball opened before its signature");
    assert!(e.contains("does not read as a gzip tarball"), "{e}");
    assert!(e.ends_with("nothing was changed"), "{e}");
    assert!(
        std::fs::read_dir(work(&l).join("new"))
            .unwrap()
            .next()
            .is_none(),
        "a member was written"
    );
}

/// A 2.1 hand's work folder stands flat and the entry reads it whole:
/// the judge answers the flat top for a new tag, and the swap and the
/// skills ride that answer. The shape stood before this work; the law
/// pins the flat road the judge now walks over both shapes with one
/// code, so it is a law that also holds today and is named as one.
#[test]
fn the_hand_over_reads_a_flat_work_folder_whole() {
    let (_r, l, h) = host();
    stand_unpack(&l, "v1.0.0");
    carry_on(&h, &l, &unpacked_flat(&l), "v9.0.0", "v1.2.3", &mut quiet()).unwrap();
    let (bin, skills, _) = paths(&l);
    let new = work(&l).join("new").display().to_string();
    assert!(
        h.ran(&format!("install -m 0755 {new}/industry {bin}/industry")),
        "{:#?}",
        h.calls.borrow()
    );
    assert!(h.ran(&format!("cp -a {new}/skills {skills}")));
}

/// The pin of a law: the member names of the pin this program carries,
/// each hashed to `body`, under a tag of the law. The real pin names the
/// real release's bytes, so a law that stands a folder through the
/// placing's checks builds its own, the way the front's laws do.
/// One member of a pin stood under `dir` with its bytes, the folders it
/// needs made: the state the installer folder of an installed release is
/// in.
fn write_member(dir: &Path, name: &str, body: &[u8]) {
    let at = dir.join(name);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, body).unwrap();
}

fn law_pin(body: &[u8]) -> industry_host::adapter::Pin {
    let mut text = "tag v9.9.9\n".to_owned();
    for name in member_names() {
        text.push_str(&format!("file {} libexec/{name}\n", sha(body)));
    }
    industry_host::adapter::parse_pin(&text).unwrap()
}

/// A release that carries no flat tar answers the placing from the
/// installer folder of the running release's own tag: the pinned folder
/// is read there, whole and against the pin, and stood through the
/// placing's own checks. That is the road a new release's init rides to
/// find the adapter files of its pin, so the law also shows the new
/// pin's program folder standing on disk once that read has run. The
/// pin compiled in names the real release's bytes, so the init itself
/// cannot run over made bytes here: the road is driven at the placing's
/// own seam and the full init is marked for the real-run list.
#[test]
fn the_placing_reads_the_installer_folder_of_the_running_release_when_no_tar_answers() {
    let d = testing::TestDir::new("industry-upgrade-installer");
    let l = Layout::under(&d);
    let pin = law_pin(b"the member");
    let own = "v8.8.8";
    let installer = industry_host::adapter::program_dir(&l, own);
    for name in pin.files.keys() {
        write_member(&installer, name, b"the member");
    }
    assert!(!l.bin().join(industry_host::adapter::ADAPTER_FILES).exists());
    let mut said = Vec::new();
    let made = industry_host::adapter::place_program(&l, &pin, None, Some(own), &mut |s| {
        said.push(s.to_owned())
    })
    .unwrap();
    assert!(made, "the folder was not made anew");
    assert!(
        !said.iter().any(|s| s.contains("no adapter files here yet")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|s| s.contains("the pinned adapter program, hashed where it runs")),
        "{said:?}"
    );
    let dir = industry_host::adapter::program_dir(&l, &pin.tag);
    assert!(dir.is_dir(), "the new pin's program folder does not stand");
    assert!(
        industry_host::adapter::folder_holds(&dir, &pin),
        "the standing folder does not answer the pin"
    );
}

/// A folder that stands where the installer folder of the running tag is
/// asked for, and does not answer the pin, is refused naming it: the
/// person hears which folder to look at, and no pinned folder is left
/// half-made.
#[test]
fn an_installer_folder_that_does_not_answer_the_pin_is_refused_naming_it() {
    let d = testing::TestDir::new("industry-upgrade-installer-refused");
    let l = Layout::under(&d);
    let pin = law_pin(b"the member");
    let own = "v8.8.8";
    let installer = industry_host::adapter::program_dir(&l, own);
    let mut first = true;
    for name in pin.files.keys() {
        let body: &[u8] = if first {
            b"wrong for the pin"
        } else {
            b"the member"
        };
        write_member(&installer, name, body);
        first = false;
    }
    let e =
        industry_host::adapter::place_program(&l, &pin, None, Some(own), &mut |_| {}).unwrap_err();
    assert!(e.contains(&installer.display().to_string()), "{e}");
    assert!(e.contains("its hash is not the pin's"), "{e}");
    assert!(
        !industry_host::adapter::program_dir(&l, &pin.tag).exists(),
        "a refusal left a pinned folder"
    );
}

/// With no flat tar beside the programs and no installer folder of the
/// running tag, the old words stay: the run is not refused, the host is
/// told to install the release with its own script or with bootstrap,
/// and nothing is claimed about a folder that is not there.
#[test]
fn no_installer_folder_and_no_tar_keeps_the_old_words() {
    let d = testing::TestDir::new("industry-upgrade-installer-absent");
    let l = Layout::under(&d);
    let pin = law_pin(b"the member");
    for own in [Some("v8.8.8"), None] {
        let mut said = Vec::new();
        let made = industry_host::adapter::place_program(&l, &pin, None, own, &mut |s| {
            said.push(s.to_owned())
        })
        .unwrap();
        assert!(!made, "a folder was claimed from nothing");
        assert!(
            said.iter().any(|s| {
                s.contains("no adapter files here yet")
                    && s.contains(
                        &l.bin()
                            .join(industry_host::adapter::ADAPTER_FILES)
                            .display()
                            .to_string(),
                    )
            }),
            "{said:?}"
        );
    }
}

/// The installer folder and the pinned folder are one folder when the
/// running tag is the pin's: the placing reads it whole into memory
/// before its put takes that same folder away, so the swap cannot empty
/// the read out from under itself. A folder that already answers the pin
/// is left; a folder that answers except for what it holds beside the
/// members is put again, exactly the pinned files after.
#[test]
fn a_tag_of_the_same_word_reads_the_folder_whole_before_the_put() {
    let d = testing::TestDir::new("industry-upgrade-installer-same");
    let l = Layout::under(&d);
    let pin = law_pin(b"the member");
    let dir = industry_host::adapter::program_dir(&l, &pin.tag);
    for name in pin.files.keys() {
        write_member(&dir, name, b"the member");
    }
    // Runnable, as the write road of the placing leaves them: only such a
    // folder may take the fast answer.
    for name in pin.files.keys() {
        std::fs::set_permissions(
            dir.join(name),
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
    }
    // It answers the pin: the fast answer leaves it, nothing is made.
    assert!(
        !industry_host::adapter::place_program(&l, &pin, None, Some("v9.9.9"), &mut |_| {})
            .unwrap(),
        "a folder that answers the pin was made over"
    );
    // Something stands beside the members: the folder no longer answers,
    // and the read still finishes whole before the put renames over it.
    std::fs::write(dir.join("left-over"), b"a file beside the members").unwrap();
    let made =
        industry_host::adapter::place_program(&l, &pin, None, Some("v9.9.9"), &mut |_| {}).unwrap();
    assert!(made, "the folder was not put again");
    assert!(
        industry_host::adapter::folder_holds(&dir, &pin),
        "the put left no folder answering the pin"
    );
    assert!(
        !dir.join("left-over").exists(),
        "what stood beside came through"
    );
}

/// The swap of a new-shape release puts the package's adapter folder
/// whole at the installer place of its tag: made through a folder beside
/// that place and renamed in, after the programs and before the check
/// runs the units. Nothing stood, so no folder was kept aside; and the
/// new shape never invents a flat adapter tar beside the programs.
#[test]
fn the_new_shape_puts_its_adapter_folder_whole_beside_its_place_and_renames_it_in() {
    let (_r, l, h) = host();
    let mut said = Vec::new();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut |s| {
        said.push(s.to_owned())
    })
    .unwrap();
    let at = industry_host::adapter::program_dir(&l, "v9.0.0")
        .display()
        .to_string();
    let package = work(&l)
        .join("new/tehas-industry-v9.0.0/adapter")
        .display()
        .to_string();
    let calls = h.calls.borrow().clone();
    let pos = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("no {line:?} in {calls:#?}"))
    };
    let clear = pos(&format!("rm -rf {at}.new"));
    let make = pos(&format!("cp -a {package} {at}.new"));
    let put = pos(&format!("mv -T {at}.new {at}"));
    assert!(clear < make && make < put, "{calls:#?}");
    let (bin, _, _) = paths(&l);
    assert!(
        pos(&format!("mv -f {bin}/industry.new {bin}/industry")) < clear,
        "the adapter folder must land with the programs, before the check"
    );
    let units = format!("{bin}/industry init --units-only");
    assert!(
        put < calls.iter().position(|c| c == &units).unwrap(),
        "the folder was not in place when the check ran"
    );
    assert!(
        !calls.iter().any(|c| c == &format!("mv -T {at} {at}.prev")),
        "a folder that never stood was kept aside"
    );
    assert!(
        !calls.iter().any(|c| {
            (c.starts_with("cp ") || c.starts_with("install "))
                && c.contains(industry_host::adapter::ADAPTER_FILES)
        }),
        "the new shape invented a flat adapter tar: {calls:#?}"
    );
    assert!(said.iter().any(|s| s == "upgraded to v9.0.0"), "{said:?}");
}

/// A check that fails takes the installer folder of the failed release
/// away and puts back the folder that stood before the swap: the record
/// of the run shows the keep, the taking and the putting back, in that
/// order, after the units step that failed.
#[test]
fn a_failed_check_takes_the_failed_adapter_folder_away_and_puts_the_old_one_back() {
    let (_r, l, h) = host();
    let installed = industry_host::adapter::program_dir(&l, "v9.0.0");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("the-old-one"), b"the folder that stood").unwrap();
    let at = installed.display().to_string();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let mut said = Vec::new();
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut |s| {
        said.push(s.to_owned())
    })
    .unwrap_err();
    assert!(e.contains("is back in place"), "{e}");
    assert!(
        said.iter()
            .any(|s| s == "v9.0.0 failed its check; putting v1.2.3 back"),
        "{said:?}"
    );
    let calls = h.calls.borrow().clone();
    let keep = format!("mv -T {at} {at}.prev");
    let take = format!("rm -rf {at}");
    let back = format!("mv -T {at}.prev {at}");
    let first = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("no {line:?} in {calls:#?}"))
    };
    let last = |line: &str| {
        calls
            .iter()
            .rposition(|c| c == line)
            .unwrap_or_else(|| panic!("no {line:?} in {calls:#?}"))
    };
    let (bin, _, _) = paths(&l);
    let units = format!("{bin}/industry init --units-only");
    assert!(first(&keep) < first(&units), "{calls:#?}");
    assert!(first(&units) < last(&take), "{calls:#?}");
    assert!(last(&take) < last(&back), "{calls:#?}");
}

/// The words the upgrade says when a container on the bridge cannot reach
/// api.github.com: the release before needs it too, so the put-back is the
/// host's network and not the release, and the words say so before the
/// put-back line, with what to open first.
const NEEDS_API: &str = "the check needs api.github.com reachable from a container on the \
     host's bridge, and it is not: open first the host's firewall for the bridge's traffic \
     out (with Docker on the host, systemctl status industry-forward and iptables -S \
     DOCKER-USER), then run the upgrade again";

#[test]
fn a_check_failed_for_want_of_api_github_com_from_the_bridge_says_so_before_the_put_back() {
    let (_r, l, h) = host();
    let (needed, files) = common::code_hosts();
    let api = provision::HostName::new("api.github.com").unwrap();
    let others: Vec<_> = needed
        .into_iter()
        .filter(|t| *t != Reaches::CodeHost(api.clone()))
        .collect();
    h.port()
        .reachable(&[others, files, vec![common::gateway()]].concat());
    let mut said = Vec::new();
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut |s| {
        said.push(s.to_owned())
    })
    .unwrap_err();
    assert!(
        e.contains("a container on the bridge cannot reach api.github.com"),
        "{e}"
    );
    let at = |line: &str| {
        said.iter()
            .position(|s| s == line)
            .unwrap_or_else(|| panic!("no {line:?} in {said:#?}"))
    };
    assert!(
        at(NEEDS_API) < at("v9.0.0 failed its check; putting v1.2.3 back"),
        "{said:#?}"
    );
}

/// A bridge whose traffic out is dropped reaches none of the hosts no
/// factory works without. The upgrade then names every one of them, in the
/// plugin's order, and the upgrade part of deploy/README.md names the same
/// hosts and quotes the line as the upgrade says it: an adopter who opens
/// only some of them is put back again.
#[test]
fn a_bridge_that_reaches_no_needed_code_host_names_them_all_as_the_guide_quotes() {
    let (_r, l, h) = host();
    let (needed, files) = common::code_hosts();
    let names: Vec<String> = needed
        .iter()
        .map(|t| match t {
            Reaches::CodeHost(n) => n.as_str().to_owned(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(names.len() > 1, "{names:?}");
    h.port()
        .reachable(&[files, vec![common::gateway()]].concat());
    let mut said = Vec::new();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut |s| {
        said.push(s.to_owned())
    })
    .unwrap_err();
    let head = format!(
        "the check needs {} reachable from a container on the host's bridge",
        names.join(" and ")
    );
    let line = said
        .iter()
        .find(|s| s.starts_with("the check needs "))
        .unwrap_or_else(|| panic!("{said:#?}"));
    let all = NEEDS_API
        .replacen("api.github.com", &names.join(" and "), 1)
        .replacen("and it is not", "and they are not", 1);
    assert_eq!(*line, all);
    let readme = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/README.md"),
    )
    .unwrap();
    let readme = readme.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        readme.contains(&format!("\"{head}")),
        "no \"{head} in deploy/README.md"
    );
    let needs = format!(
        "The check needs {} reachable from a container on the host's bridge",
        names.join(" and ")
    );
    assert!(readme.contains(&needs), "no {needs:?} in deploy/README.md");
}

/// A check that fails for another cause names no host of the bridge: the
/// words of the put-back stay those of the check.
#[test]
fn a_check_failed_for_another_cause_names_no_host_of_the_bridge() {
    let (_r, l, h) = host();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let mut said = Vec::new();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut |s| {
        said.push(s.to_owned())
    })
    .unwrap_err();
    assert!(
        said.iter()
            .any(|s| s == "v9.0.0 failed its check; putting v1.2.3 back"),
        "{said:?}"
    );
    assert!(
        !said
            .iter()
            .any(|s| s.contains("reachable from a container")),
        "{said:#?}"
    );
}

/// After a good settle the upgrade takes away nothing but the copy the
/// swap kept of a folder that stood before it. The installer folder of
/// this release's tag stays: its files are read by the new release's own
/// init, which alone may take it once the folder of its pin answers. A
/// folder of the pin, and any pinned folder of the old release, is never
/// the one this run wrote or takes.
#[test]
fn a_settled_upgrade_removes_only_the_prev_of_a_folder_that_stood() {
    // Nothing stood: the good settle takes neither the installer folder
    // nor the folder of the pin, and has no kept copy to remove.
    let (_r, l, h) = host();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let calls = h.calls.borrow().clone();
    let at = industry_host::adapter::program_dir(&l, "v9.0.0")
        .display()
        .to_string();
    // The removal that takes a folder is the one naming that folder
    // itself. The swap also clears its own copies beside the place, whose
    // names carry the folder's path with `.new` or `.prev` on it: those
    // are this run's copies, not the folder, and the law of the whole
    // place demands them even when nothing stood.
    let takes = |c: &str, home: &str| {
        c.starts_with("rm ")
            && c.split(' ')
                .next_back()
                .is_some_and(|t| t == home || t == format!("{home}/"))
    };
    assert!(
        !calls.iter().any(|c| takes(c, &at)),
        "a good settle took the installer folder this run stood: {calls:#?}"
    );
    let carried = industry_host::adapter::parse_pin(industry_host::adapter::ADAPTER_PIN).unwrap();
    let pin_dir = industry_host::adapter::program_dir(&l, &carried.tag)
        .display()
        .to_string();
    assert!(
        !calls.iter().any(|c| takes(c, &pin_dir)),
        "a run took a pinned folder: {calls:#?}"
    );
    // A folder that stood before the swap: the check passed on it, so
    // only the kept copy goes after the settle. The folder itself stays
    // for the new release's init to read.
    let (_r, l, h) = host();
    let installed = industry_host::adapter::program_dir(&l, "v9.0.0");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("the-old-one"), b"the folder that stood").unwrap();
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let at = installed.display().to_string();
    let calls = h.calls.borrow().clone();
    assert!(
        calls.iter().any(|c| c == &format!("rm -rf {at}.prev"))
            && !calls.iter().any(|c| c == &format!("rm -rf {at}")),
        "the kept copy or the folder that stood did not part right: {calls:#?}"
    );
}

/// The keeping of the adapter folder that stood travels with the other
/// keeps, before the swap begins: the first put line that fails finds the
/// way back whole, the old folder safe in `.prev`, and the restore takes
/// away both the failed folder and the copy made beside its place.
#[test]
fn the_keeping_of_the_adapter_folder_travels_with_the_other_keeps() {
    let (_r, l, h) = host();
    let installed = industry_host::adapter::program_dir(&l, "v9.0.0");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("the-old-one"), b"the folder that stood").unwrap();
    let at = installed.display().to_string();
    let package = work(&l)
        .join("new/tehas-industry-v9.0.0/adapter")
        .display()
        .to_string();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut |_| {}).unwrap_err();
    let calls = h.calls.borrow().clone();
    let pos = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("no {line:?} in {calls:#?}"))
    };
    let clear_prev = pos(&format!("rm -rf {at}.prev"));
    let keep = pos(&format!("mv -T {at} {at}.prev"));
    let clear = pos(&format!("rm -rf {at}.new"));
    let make = pos(&format!("cp -a {package} {at}.new"));
    assert!(
        clear_prev < keep,
        "a kept copy left by a run that died was not cleared before the keep: {calls:#?}"
    );
    assert!(
        keep < clear && keep < make,
        "the keeping came after the putting began: {calls:#?}"
    );
    assert!(
        calls
            .iter()
            .filter(|c| c.as_str() == format!("rm -rf {at}.new"))
            .count()
            >= 2,
        "the restore left the copy made beside the place: {calls:#?}"
    );
    assert!(
        calls.iter().any(|c| c == &format!("mv -T {at}.prev {at}")),
        "the folder that stood did not come back: {calls:#?}"
    );
}

/// A folder of the pin's tag left by the swap of a package holds the
/// pinned bytes at the mode of root's plain copy: it answers
/// [`industry_host::adapter::folder_holds`] yet could not run, so the
/// fast answer may not leave it. The read takes it whole and the put
/// ends it runnable, the data files staying at the mode of the road.
#[test]
fn a_folder_of_pinned_bytes_that_cannot_run_is_made_runnable() {
    let d = testing::TestDir::new("industry-upgrade-installer-unrunnable");
    let l = Layout::under(&d);
    let pin = law_pin(b"the member");
    let dir = industry_host::adapter::program_dir(&l, &pin.tag);
    for name in pin.files.keys() {
        write_member(&dir, name, b"the member");
        set_mode(&dir.join(name), 0o644);
    }
    assert!(
        industry_host::adapter::folder_holds(&dir, &pin),
        "the unrunnable fixture does not answer the pin"
    );
    let made =
        industry_host::adapter::place_program(&l, &pin, None, Some(&pin.tag), &mut |_| {}).unwrap();
    assert!(made, "the folder that could not run was left unrunnable");
    for name in pin.files.keys() {
        let meta = std::fs::symlink_metadata(dir.join(name)).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
        if name.ends_with(".wasm") || name.ends_with(".json") {
            assert_eq!(mode & 0o777, 0o644, "{name}");
        } else {
            assert_ne!(mode & 0o111, 0, "{name} cannot run");
        }
    }
}

/// The mode of the file at `at`, and its inode, which a file put again has
/// anew.
fn mode_and_inode(at: &Path) -> (u32, u64) {
    let meta = std::fs::symlink_metadata(at).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
    (mode & 0o7777, std::os::unix::fs::MetadataExt::ino(&meta))
}

fn set_mode(at: &Path, mode: u32) {
    let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(at, mode).unwrap();
}

/// Whether the member `name` is read and not run.
fn is_data(name: &str) -> bool {
    name.ends_with(".wasm") || name.ends_with(".json")
}

/// The adapter hosts run as users of their own, so everybody can read each
/// pinned file and run the programs once a run has gone by the folder. The
/// files are the ones that stood, no bit of who may read, write or run is taken
/// from one, none runs as its owner after it, the run says which it changed,
/// and the next run changes nothing. No other source is needed.
#[test]
fn a_pinned_file_shut_to_the_hosts_users_is_opened_where_it_stands() {
    let d = testing::TestDir::new("industry-adapter-shut-members");
    let l = Layout::under(&d);
    let pin = law_pin(b"the member");
    let dir = industry_host::adapter::program_dir(&l, &pin.tag);
    // Each with the mode it stands with and the one it ends with.
    let modes = |name: &str| match is_data(name) {
        true => [
            (0o600, 0o644),
            (0o640, 0o644),
            (0o666, 0o666),
            (0o4600, 0o644),
        ],
        false => [
            (0o500, 0o555),
            (0o744, 0o755),
            (0o775, 0o775),
            (0o4755, 0o755),
        ],
    };
    for n in 0..4 {
        let _ = std::fs::remove_dir_all(&dir);
        let mut stood = Vec::new();
        for name in pin.files.keys() {
            write_member(&dir, name, b"the member");
            set_mode(&dir.join(name), modes(name)[n].0);
            stood.push(mode_and_inode(&dir.join(name)).1);
        }
        let opens = n != 2;
        for again in [false, true] {
            let mut said = Vec::new();
            let mut say = |l: &str| said.push(l.to_owned());
            let made =
                industry_host::adapter::place_program(&l, &pin, None, None, &mut say).unwrap();
            for (name, inode) in pin.files.keys().zip(&stood) {
                let (mode, now) = mode_and_inode(&dir.join(name));
                let (was, want) = modes(name)[n];
                assert_eq!(mode, want, "{name} of mode {was:o} has {mode:o}");
                assert_eq!(now, *inode, "{name} was put again");
            }
            let opened = |name: &String| {
                format!(
                    "{}: its mode is put right for the adapter hosts",
                    dir.join(name).display()
                )
            };
            let want: Vec<String> = match opens && !again {
                true => pin.files.keys().map(opened).collect(),
                false => Vec::new(),
            };
            assert_eq!(said, want);
            assert_eq!(
                made,
                opens && !again,
                "the hosts are told of a change alone"
            );
        }
    }
}

/// No mode is changed in a folder that is not the pin's, nor through a link:
/// a file with other bytes, a file beside the pinned ones, a link at a
/// member's place, and a link at the folder's.
#[test]
fn no_mode_is_opened_on_what_is_not_the_pins() {
    let d = testing::TestDir::new("industry-adapter-not-the-pins");
    let pin = law_pin(b"the member");
    let first = pin.files.keys().next().unwrap().clone();
    for what in [
        "other bytes",
        "one more",
        "a linked member",
        "a linked folder",
    ] {
        let root = d.join(what.replace(' ', "-"));
        let l = Layout::under(&root);
        let dir = industry_host::adapter::program_dir(&l, &pin.tag);
        let elsewhere = root.join("elsewhere");
        let stands = if what == "a linked folder" {
            std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
            &elsewhere
        } else {
            &dir
        };
        for name in pin.files.keys() {
            write_member(stands, name, b"the member");
        }
        let mut files: Vec<_> = pin.files.keys().map(|n| stands.join(n)).collect();
        match what {
            "other bytes" => std::fs::write(dir.join(&first), "another").unwrap(),
            "one more" => {
                write_member(&dir, "libexec/more", b"more");
                files.push(dir.join("libexec/more"));
            }
            "a linked member" => {
                write_member(&elsewhere, "file", b"the member");
                std::fs::remove_file(dir.join(&first)).unwrap();
                std::os::unix::fs::symlink(elsewhere.join("file"), dir.join(&first)).unwrap();
                files.retain(|f| *f != dir.join(&first));
                files.push(elsewhere.join("file"));
            }
            _ => {}
        }
        files.iter().for_each(|f| set_mode(f, 0o500));
        // With no source here, a folder that is not taken is not put again.
        let mut said = Vec::new();
        let mut say = |l: &str| said.push(l.to_owned());
        let made = industry_host::adapter::place_program(&l, &pin, None, None, &mut say).unwrap();
        assert!(!made, "{what}: {said:?}");
        for f in &files {
            let mode = mode_and_inode(f).0;
            assert_eq!(mode, 0o500, "{what}: {} has {mode:o}", f.display());
        }
        assert!(
            said.iter().all(|l| l.contains("no adapter files here yet")),
            "{what}: {said:?}"
        );
    }
}

/// The members `tag`'s package carries for the laws of the disk: what
/// [`release_members`] packs, plus the adapter files of the law's own
/// bytes, in the shape the tag's package has. Their hashes answer
/// [`law_pin`]; the modes are the ones the placing and the folder that
/// endures ask of them.
pub(crate) fn pinned_members(tag: &str) -> Vec<(String, Vec<u8>, u32)> {
    let mut members = release_members(tag);
    let names = member_names();
    if provision::layout::release_is_new(tag) {
        let top = provision::layout::top_folder(tag);
        for name in &names {
            let mode = if name.ends_with(".wasm") || name.ends_with(".json") {
                0o644
            } else {
                0o755
            };
            members.push((
                format!("{top}/adapter/{name}"),
                b"the member".to_vec(),
                mode,
            ));
        }
    } else {
        let bodies: Vec<(&str, &[u8])> = names
            .iter()
            .map(|n| (n.as_str(), b"the member" as &[u8]))
            .collect();
        members.push((
            industry_host::adapter::ADAPTER_FILES.to_owned(),
            adapter_tar(&bodies),
            0o644,
        ));
    }
    members
}

/// `tag`'s release tarball as bytes, with the adapter files of
/// [`pinned_members`] beside the programs and the skills.
pub(crate) fn pinned_package(tag: &str) -> Vec<u8> {
    let made = pinned_members(tag);
    let members: Vec<(&str, &[u8], u32)> = made
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    common::release_tar(&members)
}

/// The host's own files stood before an upgrade: the programs in the
/// programs folder and the skills beside them, the way an installed host
/// has them and the keeps of the swap copy them.
pub(crate) fn stand_host_files(l: &Layout) {
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in industry_host::host_programs().unwrap() {
        std::fs::write(l.bin().join(p), "old").unwrap();
    }
    std::fs::create_dir_all(l.skills().join("millwright")).unwrap();
    std::fs::write(l.skills().join("millwright/SKILL.md"), "old").unwrap();
}

/// The first law of the disk, seen on the disk and not from any list of
/// steps: an upgrade from one release to another of the new shape ends
/// with the installer folder of the new tag still standing, and the
/// folder of the new pin made from its files whole by the placing the
/// new release's init rides. The fixture program is bytes on a shelf, no
/// binary to run, so the placing runs at its own seam over what the
/// replayed swap left on the disk.
#[test]
fn the_new_pins_adapter_folder_stands_on_disk_after_the_init_ran() {
    let (_r, l, h) = host();
    release_package_bytes(&h, "v9.0.0", &pinned_package("v9.0.0"));
    stand_host_files(&l);
    // The host of this law is one where the adapter's parent never stood:
    // no new-shape install has ever run here, and the steps must make the
    // parent themselves or the swap dies on the copy into it.
    let parent = industry_host::adapter::program_dir(&l, "v9.0.0")
        .parent()
        .unwrap()
        .to_path_buf();
    assert!(
        !parent.exists(),
        "the adapter's parent stood before the law ran: it must have a host without it"
    );
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let calls = h.calls.borrow().clone();
    let keep = calls.iter().position(|c| c.starts_with("cp -p ")).unwrap();
    // Whole, past the units step and past the settle: the sweep of the
    // old program, if it makes one, has had its turn before this looks.
    replay(&l, &calls[keep..]);
    // The old program took nothing after its good settle: the installer
    // folder of the tag stands with the release's files for the new
    // release's own init to read.
    let pin = law_pin(b"the member");
    let installer = industry_host::adapter::program_dir(&l, "v9.0.0");
    assert!(
        industry_host::adapter::folder_holds(&installer, &pin),
        "the installer folder of the tag did not survive the settle"
    );
    // The road the new release's init rides: no flat tar answers from
    // the programs folder, so the placing reads the installer folder of
    // the running tag and stands the folder of the pin from it.
    assert!(!l.bin().join(industry_host::adapter::ADAPTER_FILES).exists());
    let made =
        industry_host::adapter::place_program(&l, &pin, None, Some("v9.0.0"), &mut |_| {}).unwrap();
    assert!(made, "the placing read nothing from the installer folder");
    let home = industry_host::adapter::program_dir(&l, &pin.tag);
    assert!(
        industry_host::adapter::folder_holds(&home, &pin),
        "the folder of the new pin does not answer the pin"
    );
    for name in pin.files.keys() {
        let meta = std::fs::symlink_metadata(home.join(name))
            .unwrap_or_else(|e| panic!("{}: {e}", home.join(name).display()));
        if !(name.ends_with(".wasm") || name.ends_with(".json")) {
            let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
            assert_ne!(mode & 0o111, 0, "{name} cannot run on the disk");
        }
    }
    // Only now may the folder of the tag go, and by the new program
    // alone, whose sync stood the folder of the pin: the two are
    // different folders, and the pin's answers for the files.
    assert!(
        industry_host::adapter::take_installer_folder_away(&l, "v9.0.0", &pin),
        "the new program left the installer folder standing beside the pin's"
    );
    assert!(
        !installer.exists(),
        "the installer folder outlived the folder of the pin"
    );
}

/// The second law of the disk: a failed check puts the folder that stood
/// back exactly where it stood, its own bytes whole, and leaves nothing of
/// ours behind, the copy made beside the place and the kept folder alike.
#[test]
fn a_failed_check_leaves_the_old_folder_on_disk_and_nothing_of_ours() {
    let (_r, l, h) = host();
    release_package_bytes(&h, "v9.0.0", &pinned_package("v9.0.0"));
    stand_host_files(&l);
    let installed = industry_host::adapter::program_dir(&l, "v9.0.0");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("the-old-one"), b"the folder that stood").unwrap();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let calls = h.calls.borrow().clone();
    let keep = calls.iter().position(|c| c.starts_with("cp -p ")).unwrap();
    replay(&l, &calls[keep..]);
    assert_eq!(
        std::fs::read(installed.join("the-old-one")).unwrap(),
        b"the folder that stood",
        "the folder that stood did not come back whole"
    );
    let fresh = format!("{}.new", installed.display());
    let aside = format!("{}.prev", installed.display());
    assert!(
        !std::path::Path::new(&fresh).exists(),
        "our copy beside the place stayed: {fresh}"
    );
    assert!(
        !std::path::Path::new(&aside).exists(),
        "the kept folder stayed aside: {aside}"
    );
}

/// The third law of the disk, by name: back to a flat release the adapter
/// tar travels into the programs folder with the added programs and stands
/// there when the init of that release runs its placing, and the placing
/// reads it from there and ends the pinned folder runnable.
#[test]
fn back_to_a_flat_release_the_tar_stands_in_bin_when_the_init_runs() {
    let (_r, l, h) = host();
    release_package_bytes(&h, "v1.0.0", &pinned_package("v1.0.0"));
    stand_host_files(&l);
    run(&h, &l, CURRENT, Some("v1.0.0"), true, signed, &mut quiet()).unwrap();
    let calls = h.calls.borrow().clone();
    let units = format!("{}/industry init --units-only", l.bin().display());
    let first_units = calls.iter().position(|c| c == &units).unwrap();
    let keep = calls.iter().position(|c| c.starts_with("cp -p ")).unwrap();
    replay(&l, &calls[keep..first_units]);
    let tar = l.bin().join(industry_host::adapter::ADAPTER_FILES);
    assert!(
        tar.is_file(),
        "the tar did not travel into the programs folder with the added ones"
    );
    let pin = law_pin(b"the member");
    let home = industry_host::adapter::program_dir(&l, &pin.tag);
    let made =
        industry_host::adapter::place_program(&l, &pin, None, Some("v1.0.0"), &mut |_| {}).unwrap();
    assert!(
        made,
        "the placing read nothing from the tar that stands in bin"
    );
    assert!(
        industry_host::adapter::folder_holds(&home, &pin),
        "the folder the tar made does not answer the pin"
    );
    for name in pin.files.keys() {
        let meta = std::fs::symlink_metadata(home.join(name))
            .unwrap_or_else(|e| panic!("{}: {e}", home.join(name).display()));
        if !(name.ends_with(".wasm") || name.ends_with(".json")) {
            let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
            assert_ne!(mode & 0o111, 0, "{name} cannot run on the disk");
        }
    }
}

/// The grave case of the sweep, on the disk: the new release pins a
/// factory of its own name, so the installer folder this run stood IS the
/// folder of its pin, the folder the new units run on. A good settle
/// leaves it standing, whole against the pin and runnable, and the
/// upgrade removes nothing but the copy its swap kept of what stood.
#[test]
fn the_upgrade_to_a_release_that_pins_its_own_tag_leaves_the_folder_the_units_run_on() {
    let (_r, l, h) = host();
    let pin = law_pin(b"the member");
    let tag = pin.tag.clone();
    release_package_bytes(&h, &tag, &pinned_package(&tag));
    stand_host_files(&l);
    // A folder stood there before this run: the swap keeps a copy aside.
    let installer = industry_host::adapter::program_dir(&l, &tag);
    std::fs::create_dir_all(&installer).unwrap();
    write_member(
        &installer,
        "the-old-one",
        b"the bytes of the release before",
    );
    run(&h, &l, CURRENT, Some(&tag), false, signed, &mut quiet()).unwrap();
    let calls = h.calls.borrow().clone();
    let keep = calls.iter().position(|c| c.starts_with("cp -p ")).unwrap();
    replay(&l, &calls[keep..]);
    assert!(
        industry_host::adapter::folder_holds(&installer, &pin),
        "the settle took the folder the new units run on"
    );
    for name in pin.files.keys() {
        if !(name.ends_with(".wasm") || name.ends_with(".json")) {
            let meta = std::fs::symlink_metadata(installer.join(name))
                .unwrap_or_else(|e| panic!("{}: {e}", installer.join(name).display()));
            let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
            assert_ne!(mode & 0o111, 0, "{name} cannot run on the disk");
        }
    }
    let aside = format!("{}.prev", installer.display());
    assert!(
        !std::path::Path::new(&aside).exists(),
        "the upgrade kept what its swap copied aside: {aside}"
    );
}

/// A `.prev` left by a run that died stands at the place of the kept copy
/// before this one begins. The keeping clears that place first, as the
/// skills keep clears its own, and the mv goes whole to it, never into
/// it: when the check fails, the folder that stood comes back at its own
/// place with its own bytes, and nothing of the failed release remains.
#[test]
fn a_prev_left_from_before_is_cleared_and_the_kept_folder_lands_whole() {
    let (_r, l, h) = host();
    release_package_bytes(&h, "v9.0.0", &pinned_package("v9.0.0"));
    stand_host_files(&l);
    let installed = industry_host::adapter::program_dir(&l, "v9.0.0");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("the-old-one"), b"the folder that stood").unwrap();
    let aside = format!("{}.prev", installed.display());
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::write(
        std::path::Path::new(&aside).join("stale"),
        b"a run that died left me",
    )
    .unwrap();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, CURRENT, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let calls = h.calls.borrow().clone();
    let keep = calls.iter().position(|c| c.starts_with("cp -p ")).unwrap();
    replay(&l, &calls[keep..]);
    assert_eq!(
        std::fs::read(installed.join("the-old-one")).unwrap(),
        b"the folder that stood",
        "the folder that stood did not come back whole to its own place"
    );
    assert!(
        !installed.join("v9.0.0").exists(),
        "the keep landed inside the copy left from before"
    );
    assert!(
        !std::path::Path::new(&aside).exists(),
        "the failed release left its folder or its kept copy standing: {aside}"
    );
}

/// A host whose file commands run for real on its folders as the upgrade
/// asks them, where `industry init --units-only` answers as the program
/// that stands in the programs folder: the release it is, with the pin it
/// carries, stands its adapter program up. Everything else the fake
/// answers. So a placing that is refused fails the check of the upgrade
/// that asked for it, and the upgrade goes the way it would on a host.
pub(crate) struct Standing<'a> {
    pub(crate) h: &'a Host,
    pub(crate) l: &'a Layout,
    pub(crate) releases: &'a [Release],
}

/// A release of the laws of the steps: its tag, the pin it carries, the
/// bytes of its adapter files, and whether its init sweeps the flat tar.
/// The releases that went out before that sweep leave it.
pub(crate) struct Release {
    pub(crate) tag: &'static str,
    pin: industry_host::adapter::Pin,
    body: &'static [u8],
    sweeps: bool,
}

impl Release {
    pub(crate) fn new(
        tag: &'static str,
        adapter: &str,
        body: &'static [u8],
        sweeps: bool,
    ) -> Release {
        let mut pin = law_pin(body);
        pin.tag = adapter.to_owned();
        Release {
            tag,
            pin,
            body,
            sweeps,
        }
    }

    /// Its package in the new shape: each program holds the tag, so the
    /// host says which release stands, and the adapter folder its files.
    pub(crate) fn package(&self) -> Vec<u8> {
        self.package_of(release_members(self.tag))
    }

    /// [`Release::package`] of a release that has no `program`.
    pub(crate) fn package_without(&self, program: &str) -> Vec<u8> {
        let mut made = release_members(self.tag);
        let whole = made.len();
        made.retain(|(name, _, _)| !name.ends_with(&format!("/bin/{program}")));
        assert_eq!(made.len(), whole - 1, "{program} was not in the package");
        self.package_of(made)
    }

    fn package_of(&self, mut made: Vec<(String, Vec<u8>, u32)>) -> Vec<u8> {
        for (name, bytes, _) in &mut made {
            if name.contains("/bin/") {
                *bytes = self.tag.as_bytes().to_vec();
            }
        }
        let top = provision::layout::top_folder(self.tag);
        for name in member_names() {
            made.push((format!("{top}/adapter/{name}"), self.body.to_vec(), 0o644));
        }
        let members: Vec<(&str, &[u8], u32)> = made
            .iter()
            .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
            .collect();
        common::release_tar(&members)
    }

    /// Whether its program folder stands whole on the host.
    fn stands(&self, l: &Layout) -> bool {
        let dir = industry_host::adapter::program_dir(l, &self.pin.tag);
        industry_host::adapter::folder_holds(&dir, &self.pin)
    }
}

/// The tag of the release whose program stands on the host.
pub(crate) fn in_place(l: &Layout) -> String {
    std::fs::read_to_string(l.bin().join("industry")).unwrap()
}

impl Standing<'_> {
    fn init(&self) -> Result<(), String> {
        use industry_host::adapter::{place_program, sweep_sources};
        let tag = in_place(self.l);
        // 2.1's init knows no adapter files.
        let Some(r) = self.releases.iter().find(|r| r.tag == tag) else {
            return Ok(());
        };
        place_program(self.l, &r.pin, None, Some(&tag), &mut quiet())?;
        if r.sweeps {
            sweep_sources(self.l, &r.pin, Some(&tag));
        }
        if r.stands(self.l) {
            Ok(())
        } else {
            Err(format!("{tag}: no adapter program stands"))
        }
    }

    /// The upgrade from the release in place to `tag`, as `industry
    /// upgrade --force` runs it.
    fn upgrade(&self, tag: &str) -> Result<(), String> {
        self.upgrade_saying(tag, &mut quiet())
    }

    fn upgrade_saying(&self, tag: &str, say: &mut impl FnMut(&str)) -> Result<(), String> {
        let from = in_place(self.l);
        let from = from.trim_start_matches('v');
        run(self, self.l, from, Some(tag), true, signed, say)
    }
}

impl provision::create::Runner for Standing<'_> {
    fn ask(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        let mut out = self.h.ask(program, args)?;
        if !out.ok() {
            return Ok(out);
        }
        let (ok, stderr) = if ["cp", "install", "rm", "mv"].contains(&program) {
            // Root's umask: the tests' own may let the group write.
            let did = std::process::Command::new("sh")
                .args(["-c", "umask 022; exec \"$@\"", "sh", program])
                .args(args)
                .output()?;
            (
                did.status.success(),
                String::from_utf8_lossy(&did.stderr).into_owned(),
            )
        } else if args == ["init", "--units-only"] {
            let did = self.init();
            (did.is_ok(), did.err().unwrap_or_default())
        } else {
            return Ok(out);
        };
        out.status = Some(i32::from(!ok));
        out.stderr = stderr;
        Ok(out)
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        self.ask(program, args)
    }

    fn downloads_root(&self) -> String {
        self.h.downloads_root()
    }

    fn fetch(&self, url: &str, limit: u64, t: Duration) -> Result<Option<Vec<u8>>, String> {
        self.h.fetch(url, limit, t)
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        self.h.machines()
    }

    fn project(&self) -> Option<&str> {
        self.h.project()
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        self.h.machine_host()
    }
}

impl industry_host::HostRunner for Standing<'_> {
    fn on_named_project(&self, name: &str) -> impl provision::create::Runner + '_ {
        self.h.on_named_project(name)
    }

    fn on_clients_project(&self) -> impl provision::create::Runner + '_ {
        self.h.on_clients_project()
    }

    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        self.h.host()
    }
}

/// The upgrade 2.1.3's program drives, in the lines of its `swap` and its
/// end: the flat package `first` is unpacked in the work folder, every
/// file named as a program goes into the programs folder, the adapter tar
/// among them, and nothing of 2.1.3 takes that tar away again.
pub(crate) fn upgraded_by_2_1_3(s: &Standing, first: &Release) {
    use provision::create::Runner;
    let (l, new) = (s.l, work(s.l).join("new"));
    stand_host_files(l);
    let names = member_names();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), first.body)).collect();
    let mut programs = industry_host::host_programs().unwrap();
    for p in &programs {
        std::fs::write(new.join(p), first.tag).unwrap();
    }
    std::fs::create_dir_all(new.join("skills/millwright")).unwrap();
    std::fs::write(new.join("skills/millwright/SKILL.md"), "new").unwrap();
    let tar = industry_host::adapter::ADAPTER_FILES;
    std::fs::write(new.join(tar), adapter_tar(&files)).unwrap();
    let (bin, skills) = (l.bin().display().to_string(), l.skills());
    let (skills, new) = (skills.display().to_string(), new.display().to_string());
    let mut lines: Vec<String> = programs
        .iter()
        .map(|p| format!("cp -p {bin}/{p} {bin}/{p}.prev"))
        .collect();
    lines.push(format!("rm -rf {skills}.prev"));
    lines.push(format!("cp -a {skills} {skills}.prev"));
    programs.push(tar);
    lines.extend(
        programs
            .iter()
            .map(|p| format!("install -m 0755 {new}/{p} {bin}/{p}")),
    );
    lines.push(format!("rm -rf {skills}"));
    lines.push(format!("cp -a {new}/skills {skills}"));
    lines.push(format!("{bin}/industry init --units-only"));
    lines.push(format!("rm -rf {}", work(l).display()));
    for line in lines {
        let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
        let out = s.ask(&words[0], &words[1..]).unwrap();
        assert!(out.ok(), "{line}: {}", out.stderr);
    }
}

/// The releases of the steps: the first 2.2 release a 2.1 host comes to,
/// and the next, which carries other adapter files.
fn two_releases(first_sweeps: bool) -> [Release; 2] {
    [
        Release::new(
            "v2.2.0-alpha.11",
            "v8.0.0",
            b"the first files",
            first_sweeps,
        ),
        Release::new("v2.2.0-alpha.12", "v8.1.0", b"the next files", true),
    ]
}

/// A host of 2.1.3 upgraded to one 2.2 release, then to the next, which
/// carries other adapter files: the flat tar 2.1.3 left is the first
/// release's, and the next one stands from its own folder with nothing
/// put back. Then the same two steps back. With a first release that
/// leaves the tar, as those that are out do, and with one that sweeps it.
#[test]
fn a_host_of_2_1_3_goes_two_releases_on_and_two_back_with_nothing_put_back() {
    for first_sweeps in [false, true] {
        let (_r, l, h) = host();
        let releases = two_releases(first_sweeps);
        let [first, next] = &releases;
        for r in &releases {
            release_package_bytes(&h, r.tag, &r.package());
        }
        let mut old = release_members("v2.1.3");
        for (_, bytes, _) in old.iter_mut().filter(|(_, _, mode)| *mode == 0o755) {
            *bytes = b"v2.1.3".to_vec();
        }
        let old: Vec<(&str, &[u8], u32)> = old
            .iter()
            .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
            .collect();
        release_package_bytes(&h, "v2.1.3", &common::release_tar(&old));
        let s = Standing {
            h: &h,
            l: &l,
            releases: &releases,
        };
        let tar = l.bin().join(industry_host::adapter::ADAPTER_FILES);

        upgraded_by_2_1_3(&s, first);
        assert!(first.stands(&l));
        assert_eq!(tar.exists(), !first_sweeps, "the tar after the first step");

        s.upgrade(next.tag).unwrap();
        assert_eq!(in_place(&l), next.tag);
        assert!(next.stands(&l));
        assert!(!tar.exists(), "the old tar outlived the upgrade past it");

        s.upgrade(first.tag).unwrap();
        assert_eq!(in_place(&l), first.tag);
        assert!(first.stands(&l));

        // 2.1.3 reads the app's table under its 2.1 name alone.
        table_as_two_one_reads_it(&l);
        s.upgrade("v2.1.3").unwrap();
        assert_eq!(in_place(&l), "v2.1.3");
        assert!(!tar.exists(), "2.1.3 reads no tar and is left none");
    }
}

/// A program this release names and the older one does not have yet.
const NOT_YET: &str = "industry-millwright";

/// What a move of [`a_move_to_one_without_it`] left.
struct Moved {
    done: Result<(), String>,
    said: Vec<String>,
    /// The text of the host's [`NOT_YET`], and of its `.prev`.
    program: Option<String>,
    kept: Option<String>,
    /// The text of each other program of a host.
    others: Vec<(&'static str, Option<String>)>,
    /// The host's folders, there while this is.
    _root: testing::TestDir,
}

impl Moved {
    /// Every other program of the host is `tag`'s.
    fn others_are(&self, tag: &str) {
        assert!(self.others.len() > 2, "{:?}", self.others);
        for (name, text) in &self.others {
            assert_eq!(text.as_deref(), Some(tag), "{name}");
        }
    }
}

/// A host on the second of [`two_releases`] goes to the first, which has no
/// [`NOT_YET`]; or, with `forward`, one on the first to the second, which has
/// none then. `first_do` is done to the host before that move.
fn a_move_to_one_without_it(forward: bool, first_do: impl FnOnce(&Host, &Layout)) -> Moved {
    let (root, l, h) = host();
    let releases = two_releases(true);
    let [first, next] = &releases;
    let s = Standing {
        h: &h,
        l: &l,
        releases: &releases,
    };
    upgraded_by_2_1_3(&s, first);
    let to = if forward {
        next
    } else {
        release_package_bytes(&h, next.tag, &next.package());
        s.upgrade(next.tag).unwrap();
        first
    };
    release_package_bytes(&h, to.tag, &to.package_without(NOT_YET));
    first_do(&h, &l);
    let mut said = Vec::new();
    let done = s.upgrade_saying(to.tag, &mut |line: &str| said.push(line.to_owned()));
    let text = |name: &str| std::fs::read_to_string(l.bin().join(name)).ok();
    Moved {
        done,
        said,
        program: text(NOT_YET),
        kept: text(&format!("{NOT_YET}.prev")),
        others: industry_host::host_programs()
            .unwrap()
            .into_iter()
            .filter(|p| *p != NOT_YET)
            .map(|p| (p, text(p)))
            .collect(),
        _root: root,
    }
}

/// The folder that the adapter's folders stand in, one for each release.
fn adapter_folders(l: &Layout) -> PathBuf {
    let one = industry_host::adapter::program_dir(l, "v0.0.0");
    one.parent().unwrap().to_owned()
}

/// The files at and below `at`.
fn files_below(at: &Path) -> Vec<PathBuf> {
    let Ok(folder) = std::fs::read_dir(at) else {
        return at.is_file().then(|| at.to_owned()).into_iter().collect();
    };
    let inside = folder.map(|f| f.unwrap().path());
    inside.flat_map(|f| files_below(&f)).collect()
}

/// What a [`Cutting`] ends the upgrade with.
struct PowerCut;

/// A host whose power goes at the `at`th command that writes in the programs folder or
/// among the adapter's folders.
/// What was not yet written to the disk then is as such a cut left it on a real host:
/// the file is there, empty, for its owner alone.
struct Cutting<'a> {
    s: &'a Standing<'a>,
    at: usize,
    asked: std::cell::Cell<usize>,
    not_on_disk: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// The most that the programs folder holds, by [`Cutting::filled`].
    room: usize,
}

impl<'a> Cutting<'a> {
    fn new(s: &'a Standing<'a>, at: usize, room: usize) -> Cutting<'a> {
        Cutting {
            s,
            at,
            asked: Default::default(),
            not_on_disk: Default::default(),
            room,
        }
    }

    /// How full the programs folder is: each file counts one, and one of the next
    /// release two, so that its programs are larger than those they replace.
    fn filled(l: &Layout) -> usize {
        let files = std::fs::read_dir(l.bin()).unwrap().map(|f| f.unwrap());
        files
            .map(|f| match std::fs::read_to_string(f.path()) {
                Ok(text) if text == two_releases(true)[1].tag => 2,
                _ => 1,
            })
            .sum()
    }

    /// Where the programs stand: their folder, and the one of the adapter's folders.
    fn watched(l: &Layout) -> [String; 2] {
        [l.bin(), adapter_folders(l)].map(|at| at.display().to_string())
    }

    /// Keeps what this command left in memory alone, and what it wrote out.
    fn note(&self, program: &str, args: &[String]) {
        let files: Vec<&String> = args.iter().filter(|a| a.starts_with('/')).collect();
        let mut memory = self.not_on_disk.borrow_mut();
        let below = |f: &str, at: &str| f.strip_prefix(at).is_some_and(|r| r.starts_with('/'));
        match (program, files.as_slice()) {
            ("cp" | "install", [_, to]) => {
                let made = files_below(Path::new(to.as_str()));
                memory.extend(made.iter().map(|f| f.display().to_string()));
            }
            ("mv", [from, to]) => {
                memory.retain(|f| f != *to && !below(f, to));
                let moved = std::mem::take(&mut *memory).into_iter().map(|f| {
                    if f == **from || below(&f, from) {
                        format!("{to}{}", &f[from.len()..])
                    } else {
                        f
                    }
                });
                *memory = moved.collect();
            }
            ("rm", gone) => memory.retain(|f| !gone.iter().any(|at| f == *at || below(f, at))),
            ("sync", _) if args.first().is_some_and(|a| a == "-f") => memory.clear(),
            ("sync", files) => files.iter().for_each(|f| {
                memory.remove(*f);
            }),
            _ => {}
        }
    }

    fn cut(&self) -> ! {
        use std::os::unix::fs::PermissionsExt;
        for f in self.not_on_disk.borrow().iter() {
            if std::fs::symlink_metadata(f).is_ok_and(|m| m.is_file()) {
                std::fs::write(f, "").unwrap();
                std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
        }
        std::panic::resume_unwind(Box::new(PowerCut))
    }
}

impl provision::create::Runner for Cutting<'_> {
    fn ask(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        let mut out = self.s.ask(program, args)?;
        let bin = self.s.l.bin().display().to_string();
        let to = args.last().filter(|to| to.starts_with(&bin));
        if ["cp", "install"].contains(&program)
            && let Some(to) = to
            && Self::filled(self.s.l) > self.room
        {
            // As on a full disk: the file is there, cut short.
            std::fs::write(to, "").unwrap();
            out.status = Some(1);
            out.stderr = "No space left on device".to_owned();
            return Ok(out);
        }
        let watched = Self::watched(self.s.l);
        if ["cp", "install", "mv", "rm", "sync"].contains(&program)
            && args
                .iter()
                .any(|a| watched.iter().any(|w| a.starts_with(w)))
        {
            self.note(program, args);
            self.asked.set(self.asked.get() + 1);
            if self.asked.get() == self.at {
                self.cut();
            }
        }
        Ok(out)
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        self.ask(program, args)
    }

    fn downloads_root(&self) -> String {
        self.s.downloads_root()
    }

    fn fetch(&self, url: &str, limit: u64, t: Duration) -> Result<Option<Vec<u8>>, String> {
        self.s.fetch(url, limit, t)
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        self.s.machines()
    }

    fn project(&self) -> Option<&str> {
        self.s.project()
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        self.s.machine_host()
    }
}

impl industry_host::HostRunner for Cutting<'_> {
    fn on_named_project(&self, name: &str) -> impl provision::create::Runner + '_ {
        self.s.on_named_project(name)
    }

    fn on_clients_project(&self) -> impl provision::create::Runner + '_ {
        self.s.on_clients_project()
    }

    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        self.s.host()
    }
}

/// The power goes at each command of an upgrade that writes in the programs folder or
/// among the adapter's folders, one host for each. Every program there is whole after
/// it, the old one or the new one, `industry` first of all, and so is every kept copy
/// and each file of an adapter folder at its place. The same upgrade then goes
/// through, and the kept copies are the release before. An upgrade that has ended has
/// nothing in memory alone. With `fails` the check of the upgrade fails, so the cuts
/// fall on its way back too. With `stood` an adapter folder was at that place before:
/// it is kept aside, and put back where the upgrade fails.
fn cut_at_each_step(fails: bool, stood: bool) {
    use std::os::unix::fs::PermissionsExt;
    let releases = two_releases(true);
    let [first, next] = &releases;
    let mut cuts = 0;
    loop {
        let (_root, l, h) = host();
        let s = Standing {
            h: &h,
            l: &l,
            releases: &releases,
        };
        upgraded_by_2_1_3(&s, first);
        release_package_bytes(&h, next.tag, &next.package());
        let adapter = industry_host::adapter::program_dir(&l, next.tag);
        if fails {
            check_fails(&h, &l);
        }
        if stood {
            std::fs::create_dir_all(&adapter).unwrap();
            std::fs::write(adapter.join("the-old-one"), "the folder that stood").unwrap();
        }
        let cutting = Cutting::new(&s, cuts + 1, usize::MAX);
        let programs = industry_host::host_programs().unwrap();
        let places: Vec<PathBuf> = programs
            .iter()
            .flat_map(|p| [l.bin().join(p), l.bin().join(format!("{p}.prev"))])
            .collect();
        let text = |at: &PathBuf| std::fs::read_to_string(at).ok();
        let before: Vec<Option<String>> = places.iter().map(text).collect();
        let from = first.tag.trim_start_matches('v');
        let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(
                &cutting,
                &l,
                from,
                Some(next.tag),
                true,
                signed,
                &mut quiet(),
            )
        }));
        match went {
            Err(why) if why.is::<PowerCut>() => cuts += 1,
            Err(why) => std::panic::resume_unwind(why),
            Ok(done) => {
                assert_eq!(done.is_err(), fails, "{done:?}");
                // The new names are on the disk too: of the kept copies, of the
                // programs, and of those put back.
                let folder = format!("sync {}", l.bin().display());
                let flushed = h.calls.borrow().iter().filter(|c| **c == folder).count();
                assert_eq!(flushed, if fails { 3 } else { 2 });
                let left = cutting.not_on_disk.borrow();
                assert!(left.is_empty(), "in memory alone: {left:#?}");
                let folder = format!("sync {}", adapter_folders(&l).display());
                let flushed = h.calls.borrow().iter().filter(|c| **c == folder).count();
                let back = usize::from(fails && stood);
                assert_eq!(flushed, 1 + back, "{folder}");
                assert_eq!(adapter.join("the-old-one").is_file(), fails && stood);
                break;
            }
        }
        for (at, before) in places.iter().zip(&before) {
            let now = text(at);
            let whole = [first.tag, next.tag].map(|t| Some(t.to_owned()));
            assert!(
                now == *before || whole.contains(&now),
                "cut {cuts}: {}: {now:?}, before it {before:?}",
                at.display()
            );
        }
        let kept = PathBuf::from(format!("{}.prev", adapter.display()));
        for f in [&adapter, &kept].into_iter().flat_map(|at| files_below(at)) {
            let size = f.metadata().unwrap().len();
            assert!(size > 0, "cut {cuts}: {} is empty", f.display());
        }
        if fails {
            continue;
        }
        s.upgrade(next.tag)
            .unwrap_or_else(|e| panic!("cut {cuts}: {e}"));
        // The new release's own init took its adapter from there to the folder of its pin.
        assert!(next.stands(&l), "cut {cuts}: no adapter program stands");
        for p in &programs {
            let at = l.bin().join(p);
            assert_eq!(
                std::fs::read_to_string(&at).unwrap(),
                next.tag,
                "cut {cuts}: {p}"
            );
            assert_eq!(
                at.metadata().unwrap().permissions().mode() & 0o777,
                0o755,
                "cut {cuts}: {p}"
            );
            let kept = std::fs::read_to_string(l.bin().join(format!("{p}.prev"))).unwrap();
            assert_eq!(kept, first.tag, "cut {cuts}: {p}.prev");
        }
    }
    assert!(cuts > 4 * 5, "only {cuts} cuts");
}

/// An upgrade on a host whose programs folder has `room` for that much more, by
/// [`Cutting::filled`]: how it ended, and the text of each program after it. Nothing
/// is left beside the places.
fn with_room(large: bool, room: usize) -> (Result<(), String>, Vec<String>) {
    let (_root, l, h) = host();
    let releases = two_releases(true);
    let [first, next] = &releases;
    let s = Standing {
        h: &h,
        l: &l,
        releases: &releases,
    };
    // From the first to the next, whose programs are larger; or the other way.
    let (from, to) = if large { (first, next) } else { (next, first) };
    upgraded_by_2_1_3(&s, from);
    release_package_bytes(&h, to.tag, &to.package());
    // The copies kept before are as large as those of the release in place.
    for p in industry_host::host_programs().unwrap() {
        std::fs::write(l.bin().join(format!("{p}.prev")), from.tag).unwrap();
    }
    let small = Cutting::new(&s, usize::MAX, Cutting::filled(&l) + room);
    let current = from.tag.trim_start_matches('v');
    let done = run(
        &small,
        &l,
        current,
        Some(to.tag),
        true,
        signed,
        &mut quiet(),
    );
    let left: Vec<PathBuf> = std::fs::read_dir(l.bin())
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == "new"))
        .collect();
    assert_eq!(left, Vec::<PathBuf>::new(), "{done:?}");
    let programs = industry_host::host_programs().unwrap();
    let text = |p| std::fs::read_to_string(l.bin().join(p)).unwrap();
    (done, programs.into_iter().map(text).collect())
}

/// The programs of a release go in one after the other, so the disk needs room for one
/// more and not for all. Where the room ends in the middle, the way back has enough.
#[test]
fn an_upgrade_needs_room_for_one_program_more_and_not_for_all() {
    let [first, next] = two_releases(true);
    let are = |texts: &[String], tag: &str| texts.iter().all(|t| t == tag);

    let (done, texts) = with_room(false, 2);
    done.unwrap();
    assert!(are(&texts, first.tag), "{texts:?}");

    // Enough to begin, and not for what each larger program adds.
    let (done, texts) = with_room(true, 3);
    let e = done.unwrap_err();
    assert!(e.contains("No space left on device"), "{e}");
    assert!(
        e.contains(&format!("{} is back in place", first.tag)),
        "{e}"
    );
    assert!(are(&texts, first.tag), "{texts:?}");

    let (done, texts) = with_room(false, 0);
    let e = done.unwrap_err();
    assert!(e.ends_with("nothing was changed"), "{e}");
    assert!(are(&texts, next.tag), "{texts:?}");
}

#[test]
fn a_power_cut_at_any_step_of_an_upgrade_leaves_each_program_whole() {
    cut_at_each_step(false, false);
}

#[test]
fn a_power_cut_at_any_step_of_the_way_back_leaves_each_program_whole() {
    cut_at_each_step(true, false);
}

#[test]
fn a_power_cut_at_any_step_leaves_an_adapter_folder_that_stood_whole() {
    cut_at_each_step(false, true);
    cut_at_each_step(true, true);
}

/// The host's check fails once the release is in place.
fn check_fails(h: &Host, _: &Layout) {
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
}

/// An older release has every program of its own and none that came later:
/// the way back to it goes through, and the host is left none of those and
/// each of its own.
#[test]
fn the_way_back_leaves_no_program_the_older_release_does_not_have() {
    let moved = a_move_to_one_without_it(false, |_, _| ());
    moved.done.as_ref().unwrap();
    moved.others_are("v2.2.0-alpha.11");
    assert_eq!((&moved.program, &moved.kept), (&None, &None));
    let taken = format!("{NOT_YET}: taken away, since v2.2.0-alpha.11 does not have {NOT_YET}");
    assert!(
        moved.said.iter().any(|l| l.ends_with(&taken)),
        "{:#?}",
        moved.said
    );
}

/// One that cannot be taken away stops nothing: the line names it, the
/// command and what went wrong. A folder at the kept copy's place does it.
#[test]
fn a_program_that_cannot_be_taken_away_is_said() {
    let moved = a_move_to_one_without_it(false, |_, l| {
        let kept = l.bin().join(format!("{NOT_YET}.prev"));
        let _ = std::fs::remove_file(&kept);
        std::fs::create_dir(&kept).unwrap();
    });
    moved.done.as_ref().unwrap();
    moved.others_are("v2.2.0-alpha.11");
    let line = moved
        .said
        .iter()
        .find(|l| l.contains("take it away with sudo rm -f "))
        .unwrap_or_else(|| panic!("{:#?}", moved.said));
    assert!(line.contains(&format!("does not have {NOT_YET}")), "{line}");
    assert!(line.contains("directory"), "{line}");
}

/// A way back that was cut off goes through when it is run again, wherever
/// it stood: it ends as a whole one does, and says of the program only what
/// it did.
#[test]
fn a_way_back_that_was_cut_off_ends_like_a_whole_one() {
    let taken = "taken away, since v2.2.0-alpha.11";
    // What the cut left: which of the two files, and whether the other
    // programs were in place already.
    for (program, kept, swapped) in [
        (true, false, true),
        (true, true, true),
        (false, true, true),
        (false, false, true),
        (false, true, false),
    ] {
        let case = format!("program {program}, kept {kept}, others in place {swapped}");
        let moved = a_move_to_one_without_it(false, |_, l| {
            let bin = l.bin();
            for (name, there) in [
                (NOT_YET.to_owned(), program),
                (format!("{NOT_YET}.prev"), kept),
            ] {
                let _ = std::fs::remove_file(bin.join(&name));
                if there {
                    std::fs::write(bin.join(&name), "v2.2.0-alpha.12").unwrap();
                }
            }
            for name in industry_host::host_programs().unwrap() {
                if swapped && name != NOT_YET && name != "industry" {
                    std::fs::write(bin.join(name), "v2.2.0-alpha.11").unwrap();
                }
            }
        });
        moved
            .done
            .as_ref()
            .unwrap_or_else(|e| panic!("{case}: {e}"));
        moved.others_are("v2.2.0-alpha.11");
        assert_eq!((&moved.program, &moved.kept), (&None, &None), "{case}");
        let said = moved.said.iter().any(|l| l.contains(taken));
        assert_eq!(said, program || kept, "{case}: {:#?}", moved.said);
    }
}

/// Where the program on the host is a link, the link goes and the file it
/// names stays as it is.
#[test]
fn a_program_that_is_a_link_leaves_what_it_names() {
    let mut names = None;
    let moved = a_move_to_one_without_it(false, |_, l| {
        let (at, file) = (l.bin().join(NOT_YET), l.home().join("somebody-s-file"));
        std::fs::remove_file(&at).unwrap();
        std::fs::write(&file, "somebody's").unwrap();
        std::os::unix::fs::symlink(&file, &at).unwrap();
        names = Some((at, file));
    });
    moved.done.as_ref().unwrap();
    let (at, file) = names.unwrap();
    assert!(at.symlink_metadata().is_err(), "the link is there");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "somebody's");
    assert_eq!(moved.kept, None);
}

/// Such a program goes only once the check has passed: a way back whose
/// check fails puts the release back with all its programs.
#[test]
fn a_way_back_whose_check_fails_keeps_the_program_the_older_release_lacks() {
    let moved = a_move_to_one_without_it(false, check_fails);
    let e = moved.done.as_ref().unwrap_err();
    assert!(e.contains("industry-loop.service"), "{e}");
    moved.others_are("v2.2.0-alpha.12");
    assert_eq!(moved.program.as_deref(), Some("v2.2.0-alpha.12"));
}

/// On the way forward a release has every program this one names, so one
/// that is missing stops the upgrade, and the release that ran is back.
#[test]
fn an_upgrade_to_a_release_that_lacks_a_program_stops() {
    let moved = a_move_to_one_without_it(true, |_, _| ());
    let e = moved.done.as_ref().unwrap_err();
    assert!(e.contains(NOT_YET), "{e}");
    assert!(e.contains("v2.2.0-alpha.11 is back in place"), "{e}");
    moved.others_are("v2.2.0-alpha.11");
    assert_eq!(moved.program.as_deref(), Some("v2.2.0-alpha.11"));
}

/// Offers `tag`'s release without the Interface's program.
fn release_without_the_program(h: &Host, tag: &str) {
    let mut members = release_members(tag);
    let whole = members.len();
    members.retain(|(n, _, _)| !n.ends_with(service_containers::workshop::PROGRAM));
    assert_eq!(members.len(), whole - 1);
    let members: Vec<(&str, &[u8], u32)> = members
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    release_package_bytes(h, tag, &common::release_tar(&members));
}

/// How often the workshop's container was told to take the Interface's
/// program away.
pub(crate) fn program_taken_down(h: &Host) -> usize {
    let calls = h.port().calls();
    let told = calls.iter().filter(|c| {
        matches!(c, Call::Exec(t, run, _) if *t == workshop()
            && run.cmd.args().iter().any(|a| a == "take-down"))
    });
    told.count()
}

/// An older release's `workshop create` does not know all that this one makes
/// for the Interface's program: on the way back it is taken out of the
/// container first, whether that release has the program or not. Forward, and
/// where there is no container, nothing is.
#[test]
fn the_way_back_takes_the_program_out_of_the_container() {
    for (tag, has_it, there, times) in [
        ("v1.0.0", false, &["workshop"][..], 1),
        ("v1.0.0", true, &["workshop"][..], 1),
        ("v1.0.0", false, &[][..], 0),
        ("v9.0.0", true, &["workshop"][..], 0),
    ] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, there);
        if !has_it {
            release_without_the_program(&h, tag);
        }
        run(&h, &l, CURRENT, Some(tag), true, signed, &mut quiet()).unwrap();
        assert_eq!(program_taken_down(&h), times, "{tag} {has_it} {there:?}");
        let made = workshop_create_line(&h).is_some();
        assert_eq!(made, !there.is_empty(), "{tag} {there:?}");
    }
}

/// Before the way back takes anything out, the holds that stand on this release
/// are said: the earlier one reads the memory of before and knows none that
/// was set since. A memory that does not read is said and stops nothing.
#[test]
fn the_way_back_says_the_holds_that_stand_first() {
    let holds = "hold 7 on all, set by kim, until \u{1b}[2JMonday: wait\n";
    for (code, says) in [
        (
            0,
            "acme-web: a hold stands: \"hold 7 on all, set by kim, until ",
        ),
        (1, "acme-web: its holds do not read: "),
    ] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        h.port().answer(
            &workshop(),
            &provision::Who::User {
                name: provision::UserName::new("mill-96de3724").unwrap(),
                session: None,
            },
            &provision::GuestCommand::new(
                "/usr/local/bin/industry-millwright",
                &[
                    "memory-part",
                    "holds",
                    "/var/lib/industry-mills/96de3724/memory",
                ],
            )
            .unwrap(),
            &[provision::Ran {
                ended: provision::Ended::Exit(code),
                stdout: holds.into(),
                said: String::new(),
            }],
        );
        let mut said = Vec::new();
        let mut say = |s: &str| said.push(s.to_owned());
        run(&h, &l, CURRENT, Some("v1.0.0"), true, signed, &mut say).unwrap();
        let at = |words: &str| said.iter().position(|l| l.contains(words));
        let hold = at(says).unwrap_or_else(|| panic!("{says}: {said:#?}"));
        assert!(!said[hold].contains('\u{1b}'), "{:?}", said[hold]);
        assert!(hold < at("take away what hands").unwrap(), "{said:#?}");
        let again = at("set those that are still needed again");
        assert_eq!(again.is_some(), code == 0, "{said:#?}");
        assert_eq!(program_taken_down(&h), 1);
    }
}

/// Whether the check's last line has nothing but that it passed. Where it said
/// something of the workshop, the line points to that.
fn passes_bare(said: &[String]) -> bool {
    let ends = said.iter().find(|l| l.starts_with("the check passed"));
    match ends.expect("the check did not end").as_str() {
        "the check passed" => true,
        "the check passed, but for what it says of the workshop above" => false,
        other => panic!("{other}"),
    }
}

/// The host's check, `industry doctor`'s too, says that Caddy sends the annexes to a port that the workshop
/// was not handed yet, and only then.
#[test]
fn the_check_says_that_nobody_hears_the_annexes() {
    let to = |port: u16| format!("reverse_proxy {{\n name workshop.incus\n port {port}\n}}\n");
    let others = to(811).replace("workshop", "acme-web");
    for (names, handed, unheard) in [
        (Some(to(811)), false, true),
        (Some(to(811)), true, false),
        (Some(to(8490)), false, false),
        // The port of another machine.
        (Some(others), false, false),
        (None, false, false),
    ] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        if let Some(names) = &names {
            let at = l.root.join("etc/caddy/Caddyfile");
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, names).unwrap();
        }
        let file = "/etc/systemd/system/industry-workshop.service.d/interface.conf";
        h.port().answer(
            &workshop(),
            &provision::Who::Root,
            &provision::GuestCommand::new("test", &["-e", file]).unwrap(),
            &[provision::Ran {
                ended: provision::Ended::Exit(i32::from(!handed)),
                stdout: Vec::new(),
                said: String::new(),
            }],
        );
        let (done, said) = said_by(&h, &l, "v9.0.0");
        done.unwrap();
        let says = said.iter().any(|l| {
            l.starts_with("nobody hears the annexes")
                && l.ends_with("sudo industry workshop create")
        });
        assert_eq!(says, unheard, "{names:?} {handed}: {said:#?}");
        assert_eq!(passes_bare(&said), !unheard, "{said:#?}");
    }
}

/// The same check says that Caddy's names lead the annexes past the sockets that
/// the workshop has, and only on a host with names.
#[test]
fn the_check_says_that_the_names_lead_past_the_sockets() {
    let to = |port: u16| format!("reverse_proxy {{\n name workshop.incus\n port {port}\n}}\n");
    for (suffix, port, handed, past) in [
        (Some("tehas"), 8490, true, true),
        (Some("tehas"), 811, true, false),
        (Some("tehas"), 8490, false, false),
        (None, 8490, true, false),
    ] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        let mut answers = provision::layout::load(&l).unwrap().unwrap();
        answers.names = suffix.map(str::to_owned);
        save(&l, &answers).unwrap();
        let at = l.root.join("etc/caddy/Caddyfile");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, to(port)).unwrap();
        let file = "/etc/systemd/system/industry-workshop.service.d/interface.conf";
        h.port().answer(
            &workshop(),
            &provision::Who::Root,
            &provision::GuestCommand::new("test", &["-e", file]).unwrap(),
            &[provision::Ran {
                ended: provision::Ended::Exit(i32::from(!handed)),
                stdout: Vec::new(),
                said: String::new(),
            }],
        );
        let (done, said) = said_by(&h, &l, "v9.0.0");
        done.unwrap();
        let says = said.iter().any(|l| {
            l.starts_with("the annexes and the senders get no answer: ")
                && l.ends_with("sudo industry workshop create")
        });
        assert_eq!(says, past, "{suffix:?} {port} {handed}: {said:#?}");
        assert_eq!(passes_bare(&said), !past, "{said:#?}");
    }
}

/// The same check names a program that does not answer, with systemd's word
/// for it.
#[test]
fn the_check_names_a_program_that_does_not_answer() {
    use service_containers::workshop::AILS_SH;
    for (code, says) in [(1, true), (0, false)] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        let answer = |cmd: &str, args: &[&str], code: i32, said: &str| {
            h.port().answer(
                &workshop(),
                &provision::Who::Root,
                &provision::GuestCommand::new(cmd, args).unwrap(),
                &[provision::Ran {
                    ended: provision::Ended::Exit(code),
                    stdout: Vec::new(),
                    said: said.to_owned(),
                }],
            );
        };
        let port = provision::layout::load_settings(&l, &l.settings())
            .unwrap()
            .settings
            .workshop
            .as_ref()
            .unwrap()
            .listen
            .port();
        let url = format!("http://127.0.0.1:{port}/health");
        let ask = ["-c", AILS_SH, "ails", &url];
        answer("sh", &ask, code, "the Interface's program does not answer");
        let (done, said) = said_by(&h, &l, "v9.0.0");
        done.unwrap();
        let named = said
            .iter()
            .any(|l| l.contains("program does not answer; it"));
        assert_eq!(named, says, "{said:#?}");
    }
}

/// The same check says that the workshop does not run, with the command that
/// starts it, also where nothing of the program is there.
#[test]
fn the_check_says_that_the_workshop_does_not_run() {
    let create = "this starts it: sudo industry workshop create";
    for (runs, marked, command) in [
        (3, true, Some(create)),
        (3, false, Some(create)),
        (0, true, None),
    ] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        for (cmd, args, code) in [
            (
                "test",
                &[
                    "-e",
                    "/etc/systemd/system/industry-workshop.service.d/interface.conf",
                ][..],
                1,
            ),
            (
                "systemctl",
                &["is-active", "--quiet", "industry-workshop.service"],
                runs,
            ),
        ] {
            h.port().answer(
                &workshop(),
                &provision::Who::Root,
                &provision::GuestCommand::new(cmd, args).unwrap(),
                &[provision::Ran {
                    ended: provision::Ended::Exit(code),
                    stdout: Vec::new(),
                    said: String::new(),
                }],
            );
        }
        // systemd could not open the workshop's third socket, a run cut off.
        if !marked {
            h.port().answer(
                &workshop(),
                &provision::Who::Root,
                &provision::GuestCommand::new(
                    "systemctl",
                    &[
                        "list-units",
                        "--state=failed",
                        "--plain",
                        "--no-legend",
                        "industry-workshop-annex.socket",
                    ],
                )
                .unwrap(),
                &[provision::Ran {
                    ended: provision::Ended::Exit(0),
                    stdout: b"industry-workshop-annex.socket loaded failed failed x\n".to_vec(),
                    said: String::new(),
                }],
            );
        }
        let (done, said) = said_by(&h, &l, "v9.0.0");
        done.unwrap();
        let line = said.iter().find(|l| l.contains("nobody answers people"));
        match command {
            Some(command) => assert!(line.unwrap().ends_with(command), "{line:?}"),
            None => assert_eq!(line, None),
        }
        assert_eq!(passes_bare(&said), line.is_none(), "{said:#?}");
        let not_open = line.is_some_and(|l| {
            l.contains("; systemd could not open industry-workshop-annex.socket (its log: ")
        });
        assert_eq!(not_open, !marked, "{line:?}");
    }
}

/// Where it cannot be taken out, the older release's create does not run,
/// and the words give the command to run first.
#[test]
fn a_program_that_stays_in_the_container_stops_before_the_create() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    release_without_the_program(&h, "v1.0.0");
    h.port().fail(
        MachineOp::Exec,
        Times::Always,
        MachineFault::Unreachable(Said::new("cannot reach the machine host")),
    );
    let e = run(&h, &l, CURRENT, Some("v1.0.0"), true, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("cannot reach the machine host"), "{e}");
    let first = "\nfirst see that the container runs, then, while no industry workshop create, upgrade, \
                 annex apply or secrets unset runs, run sudo incus";
    assert!(e.contains(first), "{e}");
    // Nobody can tell whether the workshop runs, so the words do not.
    assert!(!e.contains("the workshop is stopped"), "{e}");
    assert!(e.contains(" exec workshop -- sh -c 'set -eu; "), "{e}");
    assert!(
        e.contains(
            "' take-down /etc/systemd/system /usr/local/bin/industry-interface \
             /var/lib/industry-workshop.applied /run/systemd/system /var/lib/tehas\n"
        ),
        "{e}"
    );
    assert!(workshop_create_line(&h).is_none());
}

/// A container that is stopped starts and has booted before the program is
/// taken out of it, and the older create brings the workshop up.
#[test]
fn a_stopped_container_is_brought_up_on_the_way_back() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    h.port().machine(&workshop(), Presence::Stopped);
    release_without_the_program(&h, "v1.0.0");
    run(&h, &l, CURRENT, Some("v1.0.0"), true, signed, &mut quiet()).unwrap();
    assert_eq!(program_taken_down(&h), 1);
    assert!(workshop_create_line(&h).is_some());
    let calls = h.port().calls();
    let at = |what: &str, is: &dyn Fn(&Call) -> bool| {
        calls
            .iter()
            .position(is)
            .unwrap_or_else(|| panic!("no {what} in {calls:#?}"))
    };
    let start = at("start", &|c| matches!(c, Call::Start(..)));
    let boot = at("boot", &|c| matches!(c, Call::WaitBooted(..)));
    let out = at(
        "take-away",
        &|c| matches!(c, Call::Exec(_, run, _) if run.cmd.args().iter().any(|a| a == "take-down")),
    );
    assert!(start < boot && boot < out, "{calls:#?}");
}

/// The program is out and the older create fails: the words give the command
/// that brings the workshop up, and say that it is stopped where it is.
#[test]
fn a_create_that_fails_after_the_program_is_out_says_the_workshop_is_stopped() {
    for (active, stopped) in [(3, true), (0, false)] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        release_without_the_program(&h, "v1.0.0");
        h.answer_containing(" workshop create --repo", 5, "");
        let ask = ["is-active", "--quiet", "industry-workshop.service"];
        h.port().answer(
            &workshop(),
            &provision::Who::Root,
            &provision::GuestCommand::new("systemctl", &ask).unwrap(),
            &[provision::Ran {
                ended: provision::Ended::Exit(active),
                stdout: Vec::new(),
                said: String::new(),
            }],
        );
        let e = run(&h, &l, CURRENT, Some("v1.0.0"), true, signed, &mut quiet()).unwrap_err();
        assert_eq!(program_taken_down(&h), 1);
        let end = "then sudo industry workshop create brings it up to date again";
        assert!(e.contains(end), "{e}");
        let says = e.contains(&format!("{end}; the workshop is stopped until then"));
        assert_eq!(says, stopped, "{e}");
    }
}

/// An upgrade ends well on a host whose settings have a workshop that was never
/// made, and makes none: what its check says of it fails nothing.
#[test]
fn an_upgrade_before_the_first_workshop_create_ends_well() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    let (done, said) = said_by(&h, &l, "v9.0.0");
    assert_eq!(done, Ok(()), "{said:#?}");
    let ends = said.iter().any(|x| x.starts_with("the check passed"));
    assert!(ends, "{said:#?}");
    assert!(workshop_create_line(&h).is_none());
}

/// The same words where the container itself is stopped and cannot say it.
#[test]
fn a_failed_create_with_the_container_stopped_says_the_workshop_is_stopped() {
    let (_r, l, h) = host();
    with_workshop_settings(&l);
    h.port().machine(&workshop(), Presence::Stopped);
    h.answer_containing(" workshop create --repo", 5, "");
    let e = run(&h, &l, CURRENT, Some("v9.0.0"), true, signed, &mut quiet()).unwrap_err();
    let says = "then sudo industry workshop create brings it up to date again; the workshop is \
                stopped until then";
    assert!(e.contains(says), "{e}");
}

/// To a release that has the program and takes it away by itself, forward and
/// back: where its create fails, the words say that the workshop is stopped.
#[test]
fn a_failed_create_of_a_release_with_the_program_says_the_workshop_is_stopped() {
    for (tag, active, says) in [
        ("v1.0.0", 3, true),
        ("v1.0.0", 0, false),
        ("v9.0.0", 3, true),
        ("v9.0.0", 0, false),
    ] {
        let (_r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, &["workshop"]);
        h.answer_containing(" workshop create --repo", 5, "");
        let ask = ["is-active", "--quiet", "industry-workshop.service"];
        h.port().answer(
            &workshop(),
            &provision::Who::Root,
            &provision::GuestCommand::new("systemctl", &ask).unwrap(),
            &[provision::Ran {
                ended: provision::Ended::Exit(active),
                stdout: Vec::new(),
                said: String::new(),
            }],
        );
        let e = run(&h, &l, CURRENT, Some(tag), true, signed, &mut quiet()).unwrap_err();
        let end = "then sudo industry workshop create brings it up to date again";
        assert!(e.contains(end), "{tag}: {e}");
        let said = e.contains(&format!("{end}; the workshop is stopped until then"));
        assert_eq!(said, says, "{tag} {active}: {e}");
    }
}

/// An upgrade past the old tar whose check fails for another reason puts
/// the first release back, and the tar, which answers that release's pin
/// and not the next one's, is still there for it.
#[test]
fn a_failed_check_past_the_old_tar_leaves_the_tar_to_the_release_put_back() {
    let (_r, l, h) = host();
    let releases = two_releases(false);
    let [first, next] = &releases;
    release_package_bytes(&h, next.tag, &next.package());
    let s = Standing {
        h: &h,
        l: &l,
        releases: &releases,
    };
    upgraded_by_2_1_3(&s, first);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let e = s.upgrade(next.tag).unwrap_err();
    assert!(e.contains("industry-loop.service"), "{e}");
    assert!(next.stands(&l), "the next release never stood: {e}");
    let calls = h.calls.borrow().clone();
    let units = format!("{}/industry init --units-only", l.bin().display());
    let ran = calls.iter().filter(|c| **c == units).count();
    assert_eq!(ran, 3, "2.1.3's step, the next release and the way back");
    assert_eq!(in_place(&l), first.tag);
    assert!(first.stands(&l));
    assert!(
        l.bin()
            .join(industry_host::adapter::ADAPTER_FILES)
            .is_file(),
        "the tar of the release put back was taken away"
    );
}

/// Where neither the folder of the running release nor the flat tar
/// answers the pin, nothing is placed and the refusal names both, each
/// with what is wrong in it.
#[test]
fn a_folder_and_a_tar_that_both_miss_the_pin_are_refused_naming_both() {
    let d = testing::TestDir::new("industry-upgrade-both-refused");
    let l = Layout::under(&d);
    let pin = law_pin(b"the member");
    let folder = industry_host::adapter::program_dir(&l, "v8.8.8");
    let names = member_names();
    for name in &names {
        write_member(&folder, name, b"other bytes");
    }
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"old"[..])).collect();
    let tar = l.bin().join(industry_host::adapter::ADAPTER_FILES);
    write_member(
        &l.bin(),
        industry_host::adapter::ADAPTER_FILES,
        &adapter_tar(&files),
    );
    let e = industry_host::adapter::place_program(&l, &pin, None, Some("v8.8.8"), &mut quiet())
        .unwrap_err();
    for at in [&folder, &tar] {
        assert!(e.contains(&format!("{}: ", at.display())), "{e}");
    }
    assert_eq!(e.matches("its hash is not the pin's").count(), 2, "{e}");
    assert!(
        !industry_host::adapter::program_dir(&l, &pin.tag).exists(),
        "bytes that miss the pin were placed"
    );
    assert!(tar.is_file(), "a tar that misses the pin was taken away");
}

/// The version of 2.2 the laws of the way back run as: a release with the
/// adapter hosts.
const ON_2_2: &str = "2.2.0-rc.1";
/// The 2.1 release the way back moves to: it has no adapter host.
const BACK_TO: &str = "v2.1.8";
/// Two rows of the host's adapter hosts, as 2.2's init writes their units.
const HOST_ROWS: [&str; 2] = ["cee521c9", "da756ab9"];
/// The row of the workshop's container's adapter host.
const CONTAINER_ROW: &str = "16b9b025";

/// A 2.2 host's adapter hosts: each row's unit and its drop-in folder, as
/// 2.2's init leaves them, and the 2.1 release on the storage.
fn with_adapter_hosts(l: &Layout, h: &Host) {
    released(h, BACK_TO);
    table_as_two_one_reads_it(l);
    for id in HOST_ROWS {
        let unit = l.units().join(format!("industry-adapter@{id}.service"));
        std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
        std::fs::write(&unit, "[Unit]\n").unwrap();
        std::fs::create_dir_all(l.units().join(format!("industry-adapter@{id}.service.d")))
            .unwrap();
    }
}

/// The workshop's container with one adapter host, its rows file as 2.2's
/// workshop create writes it.
fn with_container_adapter_host(h: &Host) {
    let rows = format!("{{\"rows\":[{{\"id\":\"{CONTAINER_ROW}\",\"spki\":[]}}]}}");
    h.port().file(
        &workshop(),
        &provision::GuestPath::new("/etc/industry/adapter/rows.json").unwrap(),
        rows.as_bytes(),
    );
}

/// The workshop rows of the host's own rows file, which 2.2's workshop
/// create keeps there beside the host's.
const WORKSHOP_ROWS: [&str; 2] = [CONTAINER_ROW, "0a1b2c3d"];

/// The host's own rows file as 2.2 keeps it: the host's rows, and
/// `workshop`'s with the place of the workshop.
fn with_host_rows(l: &Layout, workshop: &[&str]) {
    let row = |id: &str, place: &str| provision::RowEntry {
        id: id.to_owned(),
        place: place.to_owned(),
        repository: format!("tehas-app/{place}-{id}"),
        spki: Vec::new(),
    };
    let doc = provision::RowsDoc {
        listener: provision::Listener {
            name: "industry".to_owned(),
            port: 8443,
            addresses: Vec::new(),
            spki: Vec::new(),
        },
        also: Vec::new(),
        rows: HOST_ROWS
            .iter()
            .map(|id| row(id, "host"))
            .chain(workshop.iter().map(|id| row(id, "workshop")))
            .collect(),
        factories: Vec::new(),
    };
    let at = provision::rows_file(l);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, provision::render_rows(&doc)).unwrap();
}

/// The container's rows file cannot be read: the machine host does not
/// answer.
fn container_rows_unread(h: &Host) {
    h.port().fail(
        MachineOp::Read,
        Times::Always,
        MachineFault::Unreachable(Said::new("cannot reach the machine host")),
    );
}

/// The commands the words give for the container's adapter hosts, each
/// from the container's name on: the machine port's command line is the
/// adapter's alone. Each starts as a person runs it, with sudo incus.
fn container_stops(e: &str) -> Vec<String> {
    let (_, run) = e
        .rsplit_once("stop them with ")
        .unwrap_or_else(|| panic!("{e}"));
    run.split("; sudo incus")
        .enumerate()
        .map(|(i, c)| {
            let c = if i == 0 {
                c.strip_prefix("sudo incus")
                    .unwrap_or_else(|| panic!("{e}"))
            } else {
                c
            };
            let at = c
                .find(" exec workshop -- ")
                .unwrap_or_else(|| panic!("{e}"));
            c[at..].to_owned()
        })
        .collect()
}

/// The command that stops every adapter host in the container, as it
/// runs pasted into a shell.
const EVERY_CONTAINER_HOST: &str = " exec workshop -- sh -c 'for u in \
    /etc/systemd/system/industry-adapter@*.service; do [ -f \"$u\" ] && \
    systemctl disable --now \"$(basename \"$u\")\"; done'";

/// Those words, pasted, reach the container's shell whole: each adapter host's
/// unit is told to stop, and nothing else is.
#[test]
fn the_command_for_every_adapter_host_runs_as_it_is_pasted() {
    let dir = testing::TestDir::new("every-host");
    let at = |name: &str| dir.path().join(name);
    std::fs::create_dir_all(at("units")).unwrap();
    for unit in [
        "industry-adapter@a.service",
        "industry-adapter@b.service",
        "other.service",
    ] {
        std::fs::write(at("units").join(unit), "").unwrap();
    }
    let rest = "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done; shift; exec \"$@\"\n";
    testing::write_exe(&at("bin/sudo"), rest);
    let says = format!("#!/bin/sh\necho \"$*\" >> '{}'\n", at("log").display());
    testing::write_exe(&at("bin/systemctl"), &says);
    let line = format!("sudo incus{EVERY_CONTAINER_HOST}")
        .replace("/etc/systemd/system", &at("units").display().to_string());
    let did = std::process::Command::new("/bin/sh")
        .args(["-c", &line])
        .env("PATH", format!("{}:/usr/bin:/bin", at("bin").display()))
        .status()
        .unwrap();
    assert!(did.success());
    let told = std::fs::read_to_string(at("log")).unwrap();
    assert_eq!(
        told,
        "disable --now industry-adapter@a.service\ndisable --now industry-adapter@b.service\n"
    );
}

/// The units the container was told to stop and disable.
fn container_disabled(h: &Host) -> Vec<String> {
    h.port()
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::Exec(t, run, _) if t == workshop() && run.cmd.program() == "systemctl" => {
                let args = run.cmd.args();
                (args.len() == 3 && args[0] == "disable" && args[1] == "--now")
                    .then(|| args[2].clone())
            }
            _ => None,
        })
        .collect()
}

fn host_disabled(h: &Host) -> Vec<String> {
    h.calls
        .borrow()
        .iter()
        .filter_map(|c| c.strip_prefix("systemctl disable --now industry-adapter@"))
        .map(|rest| format!("industry-adapter@{rest}"))
        .collect()
}

/// The way back from 2.2 to 2.1 stops and disables 2.2's adapter hosts on
/// the host, which 2.1 does not use, and only once 2.1's units have passed
/// the check: before that a failure puts 2.2 back whole. Their unit files
/// stay, so the way up again starts them as it found them.
#[test]
fn the_way_back_to_2_1_stops_the_adapter_hosts_on_the_host_after_the_check() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    let mut said = Vec::new();
    run(
        &h,
        &l,
        ON_2_2,
        Some(BACK_TO),
        true,
        signed,
        &mut |s: &str| {
            said.push(s.to_owned());
        },
    )
    .unwrap();
    let units: Vec<String> = HOST_ROWS
        .iter()
        .map(|id| format!("industry-adapter@{id}.service"))
        .collect();
    assert_eq!(host_disabled(&h), units, "{:#?}", h.calls.borrow());
    let calls = h.calls.borrow();
    let last = |starts: &str| calls.iter().rposition(|c| c.starts_with(starts)).unwrap();
    let first = |starts: &str| calls.iter().position(|c| c.starts_with(starts)).unwrap();
    let bin = l.bin().display().to_string();
    let down = first("systemctl disable --now industry-adapter@");
    assert!(last(&format!("{bin}/industry init --units-only")) < down);
    assert!(last("systemctl is-active") < down, "{calls:#?}");
    drop(calls);
    for unit in &units {
        assert!(l.units().join(unit).is_file(), "{unit} was taken away");
        assert!(
            said.iter()
                .any(|s| s.contains(unit.as_str()) && s.contains(BACK_TO)),
            "{unit}: {said:#?}"
        );
    }
    let upgraded = said.iter().position(|s| s == "upgraded to v2.1.8").unwrap();
    let stopped = said
        .iter()
        .position(|s| s.contains(units[0].as_str()))
        .unwrap();
    assert!(upgraded < stopped, "{said:#?}");
}

/// The way back from 2.2 to 2.1 while industry.toml and a factory's
/// factory.toml name the app's table `[adapter]`, which 2.1 does not read
/// (tehas-app/tehas-industry#3180): the upgrade names each file and the
/// rename to its 2.1 name before it downloads anything, and nothing is
/// changed: the settings, the programs and the adapter hosts stay.
#[test]
fn the_way_back_to_2_1_names_each_file_that_holds_the_new_table_first() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, text.replace("\n[github]\n", "\n[adapter]\n")).unwrap();
    let factory = l.settings().join("factories/acme-web/factory.toml");
    let mut own = std::fs::read_to_string(&factory).unwrap();
    own.push_str("\n[adapter]\napp_id = 654321\nslug = \"acme-web-app\"\n");
    std::fs::write(&factory, &own).unwrap();
    let before = (
        std::fs::read_to_string(&toml).unwrap(),
        std::fs::read_to_string(&factory).unwrap(),
    );
    let e = run(&h, &l, ON_2_2, Some(BACK_TO), true, signed, &mut quiet()).unwrap_err();
    for want in [
        "industry.toml, factories/acme-web/factory.toml",
        "rename [adapter] to [github]",
        "industry-pull.service",
        "nothing was changed",
    ] {
        assert!(e.contains(want), "{want}: {e}");
    }
    assert!(downloads(&l, BACK_TO).is_empty(), "nothing was downloaded");
    assert_eq!(
        (
            std::fs::read_to_string(&toml).unwrap(),
            std::fs::read_to_string(&factory).unwrap(),
        ),
        before,
        "the settings stay as they were"
    );
    assert!(host_disabled(&h).is_empty(), "{:#?}", h.calls.borrow());
}

/// The same way back with industry.toml under the old name and one
/// factory's file under the new: that file is named alone.
#[test]
fn the_way_back_to_2_1_names_a_factory_file_alone() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    let factory = l.settings().join("factories/acme-web/factory.toml");
    let mut own = std::fs::read_to_string(&factory).unwrap();
    own.push_str("\n[adapter]\napp_id = 654321\nslug = \"acme-web-app\"\n");
    std::fs::write(&factory, &own).unwrap();
    let e = run(&h, &l, ON_2_2, Some(BACK_TO), true, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("is [adapter] in factories/acme-web/factory.toml, and"),
        "{e}"
    );
    assert!(!e.contains("industry.toml,"), "{e}");
    assert!(downloads(&l, BACK_TO).is_empty(), "nothing was downloaded");
}

/// The way back to a release that does not read `[workshop] public_text`
/// names the line that comes out before it downloads anything, whatever the
/// line says, and nothing is changed. Without the line, and to a release
/// that reads it, the upgrade goes on.
#[test]
fn the_way_back_names_the_public_text_line_first() {
    for (to, line, refused) in [
        ("v2.2.2", "public_text = true\n", true),
        ("v2.2.2", "public_text = false\n", true),
        ("v2.2.2-rc.2", "public_text = true\n", true),
        ("v2.2.2", "", false),
        ("v2.2.3-rc.1", "public_text = true\n", false),
    ] {
        let (_r, l, h) = host();
        with_adapter_hosts(&l, &h);
        with_workshop_settings(&l);
        released(&h, to);
        let toml = l.settings().join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let text = text.replacen("\n[workshop]\n", &format!("\n[workshop]\n{line}"), 1);
        std::fs::write(&toml, &text).unwrap();
        let got = run(&h, &l, "2.2.3", Some(to), true, signed, &mut quiet());
        if !refused {
            assert!(!downloads(&l, to).is_empty(), "{to}: {line:?}: {got:?}");
            continue;
        }
        let e = got.unwrap_err();
        for want in [
            "industry.toml",
            "take out the line public_text under [workshop]",
            "industry-pull.service",
            "nothing was changed",
        ] {
            assert!(e.contains(want), "{to}: {want}: {e}");
        }
        assert!(downloads(&l, to).is_empty(), "nothing was downloaded");
        assert_eq!(std::fs::read_to_string(&toml).unwrap(), text);
    }
}

/// A way back whose check fails puts 2.2 back whole: its adapter hosts
/// are never stopped.
#[test]
fn a_way_back_that_fails_its_check_leaves_the_adapter_hosts_running() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    with_container_adapter_host(&h);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, ON_2_2, Some(BACK_TO), true, signed, &mut quiet()).unwrap_err();
    assert!(host_disabled(&h).is_empty(), "{:#?}", h.calls.borrow());
    assert!(container_disabled(&h).is_empty());
}

/// A move between two releases that both have the adapter hosts, back or
/// forward, leaves them as they run.
#[test]
fn a_move_within_2_2_leaves_the_adapter_hosts_alone() {
    for (from, to) in [(ON_2_2, "v2.2.0-beta.4"), ("2.2.0-beta.4", "v2.2.0-rc.1")] {
        let (_r, l, h) = host();
        with_adapter_hosts(&l, &h);
        released(&h, to);
        run(&h, &l, from, Some(to), true, signed, &mut quiet()).unwrap();
        assert!(host_disabled(&h).is_empty(), "{from} to {to}");
    }
}

/// Every release whose adapter step makes a client pair in the operator's
/// folder of a factory, as its own source has it (`ensure_cert` of the
/// factory in industry-host/src/adapter.rs). v2.2.0-alpha.4 has no such step
/// yet, and v2.2.2 makes no pair any more: its two candidates still did.
const MAKE_PAIRS: [&str; 22] = [
    "v2.2.0-alpha.5",
    "v2.2.0-alpha.6",
    "v2.2.0-alpha.7",
    "v2.2.0-alpha.8",
    "v2.2.0-alpha.9",
    "v2.2.0-alpha.10",
    "v2.2.0-alpha.11",
    "v2.2.0-alpha.12",
    "v2.2.0-beta.1",
    "v2.2.0-beta.2",
    "v2.2.0-beta.3",
    "v2.2.0-beta.4",
    "v2.2.0-beta.5",
    "v2.2.0-beta.6",
    "v2.2.0-beta.7",
    "v2.2.0-rc.1",
    "v2.2.0-rc.2",
    "v2.2.0",
    "v2.2.1-rc.1",
    "v2.2.1",
    "v2.2.2-rc.1",
    "v2.2.2-rc.2",
];

/// The way back to a release that can replace or delete a factory's client
/// files names each folder no setting names, with the command that moves it
/// away, and goes on. A move to any other release says nothing of them, and
/// a pair the settings name is not spoken of (tehas-app/tehas-industry#3271).
#[test]
fn the_way_back_names_client_files_the_older_release_can_delete() {
    let said_of = |from: &str, to: &str, named: bool| {
        let (_r, l, h) = host();
        with_adapter_hosts(&l, &h);
        released(&h, to);
        let at = industry_host::adapter::upstream_dir(&l, "acme-web");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("client.key"), "the operator's").unwrap();
        let toml = l.settings().join("factories/acme-web/factory.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let other = |line: &&str| !line.starts_with("adapter_client_");
        let mut lines: Vec<&str> = text.lines().filter(other).collect();
        if named {
            lines.insert(
                0,
                "adapter_client_cert = \"/etc/industry/upstream/acme-web/client.pem\"",
            );
        }
        std::fs::write(&toml, lines.join("\n")).unwrap();
        let mut said = Vec::new();
        run(&h, &l, from, Some(to), true, signed, &mut |e| {
            said.push(e.to_owned())
        })
        .unwrap();
        assert!(at.join("client.key").exists(), "{from} to {to}");
        let moves = format!("sudo mv {} /root/acme-web-client-files", at.display());
        said.iter().filter(|e| e.ends_with(&moves)).count()
    };
    let silent = |to: &&&str| said_of("2.2.3", to, false) != 1;
    let silent: Vec<_> = MAKE_PAIRS.iter().filter(silent).collect();
    assert!(silent.is_empty(), "not a word before {silent:?}");
    for (to, why) in [
        ("v2.2.0-alpha.4", "before it"),
        ("v2.2.2", "the first after"),
    ] {
        assert_eq!(said_of("2.2.3", to, false), 0, "{to}: {why}");
    }
    assert_eq!(said_of("2.2.2", "v2.2.2-rc.2", false), 1);
    assert_eq!(said_of("2.2.2-rc.1", "v2.2.1", false), 1);
    assert_eq!(said_of("2.2.2", "v2.2.1", true), 0, "the settings name it");
    assert_eq!(said_of("2.2.2", BACK_TO, false), 0, "2.1 has no such pair");
    assert_eq!(said_of("2.2.1", "v2.2.2", false), 0, "forward");
}

/// What a way back finds: the factory's tag, the pin its `adapter_spki`
/// names, whether it has an app of its own, whether another factory names the
/// key too, the files in the folder, and what reading the key ends with.
struct Found {
    tag: &'static str,
    names: char,
    own_app: bool,
    other_names_it: bool,
    files: &'static [&'static str],
    read: i32,
}

/// The factory's key, `aaaa...`, stands and reads, and `adapter_spki` names
/// it.
const NAMED: Found = Found {
    tag: "v2.2.1",
    names: 'a',
    own_app: false,
    other_names_it: false,
    files: &["client.key", "client.pem"],
    read: 0,
};

/// The way back to `to`: its refusal, and what was said of the folder.
/// A refusal comes before anything is fetched or cleared.
fn way_back(to: &str, f: &Found) -> (Option<String>, String) {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    released(&h, to);
    let at = industry_host::adapter::upstream_dir(&l, "acme-web");
    std::fs::create_dir_all(&at).unwrap();
    for file in f.files {
        std::fs::write(at.join(file), "the operator's").unwrap();
    }
    let pem = at.join("client.pem").display().to_string();
    h.answer_containing(&pem, f.read, &format!("{}\n", "a".repeat(64)));
    let web = l.settings().join("factories/acme-web");
    let text = std::fs::read_to_string(web.join("factory.toml")).unwrap();
    let kept = |line: &&str| !line.starts_with("adapter_") && !line.starts_with("tag = ");
    let text: Vec<&str> = text.lines().filter(kept).collect();
    let toml = |tag: &str, names: char, more: &str| {
        let pin = names.to_string().repeat(64);
        let text = text.join("\n");
        format!("tag = \"{tag}\"\nadapter_spki = [\"{pin}\"]\n{text}\n{more}")
    };
    let app = "[adapter]\napp_id = 7\nslug = \"acme\"\n";
    let own = toml(f.tag, f.names, if f.own_app { app } else { "" });
    std::fs::write(web.join("factory.toml"), own).unwrap();
    if f.other_names_it {
        let api = l.settings().join("factories/acme-api");
        std::fs::create_dir_all(&api).unwrap();
        let env = std::fs::read_to_string(web.join("instance.env")).unwrap();
        std::fs::write(
            api.join("instance.env"),
            env.replace("acme-web", "acme-api"),
        )
        .unwrap();
        std::fs::write(api.join("factory.toml"), toml(f.tag, 'a', "")).unwrap();
    }
    // One pin named by two factories: these settings do not load.
    let twice = f.other_names_it && f.names == 'a';
    assert_eq!(settings::load(&l.settings()).is_err(), twice);
    let mut said = Vec::new();
    let done = run(&h, &l, "2.2.3", Some(to), true, signed, &mut |e| {
        said.push(e.to_owned())
    });
    let mv = format!("sudo mv {} /root/acme-web-client-files", at.display());
    if let Err(e) = &done {
        assert!(e.contains(&mv) && e.ends_with("nothing was changed"), "{e}");
        assert!(!said.iter().any(|e| e.starts_with("download ")), "{to}");
        assert!(!h.ran("rm -rf"), "{to}");
    }
    said.retain(|e| e.contains(&mv));
    (done.err(), said.join("\n"))
}

/// Client files that no setting names, with `adapter_spki` still naming
/// their key: a release that refuses a pin in two places would fail on them
/// after the swap, so the way back to it stops first, with the command that
/// moves them away. The first five that make pairs do not refuse it: said.
#[test]
fn a_way_back_that_the_older_release_would_fail_stops_before_the_download() {
    let first = MAKE_PAIRS.iter().position(|t| *t == "v2.2.0-alpha.10");
    let (before, since) = MAKE_PAIRS.split_at(first.unwrap());
    for to in since {
        let e = way_back(to, &NAMED).0;
        let e = e.unwrap_or_else(|| panic!("went on to {to}"));
        assert!(e.contains("adapter_spki of acme-web still names"), "{e}");
    }
    for to in before {
        let (e, said) = way_back(to, &NAMED);
        assert_eq!(e, None, "{to}");
        assert!(said.ends_with("-client-files"), "{to}: {said}");
    }
    assert_eq!(way_back("v2.2.2", &NAMED).0, None, "it makes no pair");
}

/// The older release pins these files for a factory of 2.2 with no app of
/// its own, by that factory's key. Any other goes back, and is told of them.
#[test]
fn a_way_back_that_the_older_release_would_pass_goes_on() {
    for (why, found) in [
        (
            "another key",
            Found {
                names: 'b',
                ..NAMED
            },
        ),
        (
            "an app of its own",
            Found {
                own_app: true,
                ..NAMED
            },
        ),
        (
            "a tag below 2.2",
            Found {
                tag: "v2.1.9",
                ..NAMED
            },
        ),
        (
            "named by another factory",
            Found {
                names: 'b',
                other_names_it: true,
                ..NAMED
            },
        ),
    ] {
        let (e, said) = way_back("v2.2.1", &found);
        assert_eq!(e, None, "{why}");
        assert!(said.ends_with("-client-files"), "{why}: {said}");
    }
}

/// A key that does not read may be the one `adapter_spki` names, and the
/// older release writes over the files: every way back to one stops first.
#[test]
fn a_way_back_stops_at_client_files_that_do_not_read() {
    for to in MAKE_PAIRS {
        for (files, read) in [(NAMED.files, 1), (&["client.key"][..], 0)] {
            let found = Found {
                files,
                read,
                ..NAMED
            };
            let e = way_back(to, &found).0;
            let e = e.unwrap_or_else(|| panic!("went on to {to}"));
            assert!(e.contains("could not be read"), "{e}");
        }
    }
    let own_app = Found {
        read: 1,
        own_app: true,
        ..NAMED
    };
    assert_eq!(
        way_back("v2.2.1", &own_app).0,
        None,
        "it touches no such files"
    );
    let next = Found {
        files: &["client-next.key"],
        ..NAMED
    };
    assert_eq!(way_back("v2.2.1", &next).0, None, "nor writes this one");
}

/// Settings that do not load tell nothing of the key: said, and it goes on.
#[test]
fn a_way_back_with_settings_that_do_not_load_says_the_key_is_not_known() {
    let twice = Found {
        other_names_it: true,
        ..NAMED
    };
    let (e, said) = way_back("v2.2.1", &twice);
    assert_eq!(e, None);
    assert!(said.contains("their key is not known"), "{said}");
}

/// In the workshop's container the adapter hosts stop once 2.1's own
/// workshop create has taken the container: they are 2.2's workshop's
/// until then.
#[test]
fn the_way_back_to_2_1_stops_the_containers_adapter_hosts_after_its_create() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    with_container_adapter_host(&h);
    let mut said = Vec::new();
    run(
        &h,
        &l,
        ON_2_2,
        Some(BACK_TO),
        true,
        signed,
        &mut |s: &str| {
            said.push(s.to_owned());
        },
    )
    .unwrap();
    let unit = format!("industry-adapter@{CONTAINER_ROW}.service");
    assert_eq!(container_disabled(&h), std::slice::from_ref(&unit));
    let create = said
        .iter()
        .position(|s| s == "bring the workshop's container up to date")
        .unwrap();
    let stopped = said
        .iter()
        .rposition(|s| s.contains(unit.as_str()))
        .unwrap_or_else(|| panic!("{said:#?}"));
    assert!(create < stopped, "{said:#?}");
}

/// A bring-up that fails leaves the container's adapter hosts running
/// beside 2.2's workshop, and the words say how to stop them once the
/// container has taken 2.1.
#[test]
fn a_way_back_whose_bring_up_fails_names_the_containers_adapter_hosts() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    with_container_adapter_host(&h);
    h.answer("systemd-run", 1, "");
    let e = run(&h, &l, ON_2_2, Some(BACK_TO), true, signed, &mut quiet()).unwrap_err();
    assert!(container_disabled(&h).is_empty());
    assert_eq!(
        host_disabled(&h).len(),
        2,
        "the host's were stopped all the same"
    );
    assert!(e.contains("upgraded to v2.1.8"), "{e}");
    // The words name the command a person runs in the container; the law
    // reads them from the container's name on, as the machine port's
    // command line is the adapter's alone.
    assert!(
        e.contains(" exec workshop -- systemctl disable --now industry-adapter@16b9b025.service"),
        "{e}"
    );
}

/// An adapter host that does not stop fails the way back's last step with
/// the command that stops it, and the host stays on 2.1: it passed its
/// check.
#[test]
fn an_adapter_host_that_does_not_stop_is_named_with_its_command() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    h.answer(
        "systemctl disable --now industry-adapter@cee521c9.service",
        1,
        "",
    );
    let e = run(&h, &l, ON_2_2, Some(BACK_TO), true, signed, &mut quiet()).unwrap_err();
    assert!(e.starts_with("upgraded to v2.1.8, but"), "{e}");
    assert!(
        e.contains("sudo systemctl disable --now industry-adapter@cee521c9.service"),
        "{e}"
    );
    assert_eq!(
        host_disabled(&h).len(),
        2,
        "one that fails stops none of the others"
    );
    let bin = l.bin().display().to_string();
    assert!(!h.ran(&format!("install -m 0755 {bin}/industry.prev")));
}

/// A way back that cannot tell whether the workshop's container is here
/// does not count it as gone: its adapter hosts may still run there, and
/// 2.1's own workshop create knows nothing of them. The way back ends with
/// words that say so and the command that stops each, and the container is
/// not touched, as no create of 2.1 has taken it. The machine host that
/// cannot tell the container cannot give its rows either: the units are
/// the workshop's rows of the host's own rows file.
#[test]
fn a_way_back_that_cannot_tell_the_container_names_its_adapter_hosts() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    with_workshop_settings(&l);
    with_host_rows(&l, &WORKSHOP_ROWS);
    containers(&h, &["workshop"]);
    with_container_adapter_host(&h);
    h.port().exists_as(
        &workshop(),
        Err(MachineFault::Unreachable(Said::new(
            "cannot reach the machine host",
        ))),
    );
    container_rows_unread(&h);
    let e = run(&h, &l, ON_2_2, Some(BACK_TO), true, signed, &mut quiet()).unwrap_err();
    assert!(e.starts_with("upgraded to v2.1.8, but"), "{e}");
    assert!(e.contains("cannot reach the machine host"), "{e}");
    let stops: Vec<String> = WORKSHOP_ROWS
        .iter()
        .map(|id| {
            format!(" exec workshop -- systemctl disable --now industry-adapter@{id}.service")
        })
        .collect();
    assert_eq!(container_stops(&e), stops, "{e}");
    assert!(container_disabled(&h).is_empty());
    assert!(
        workshop_create_line(&h).is_none(),
        "{:#?}",
        h.calls.borrow()
    );
    assert_eq!(
        host_disabled(&h).len(),
        2,
        "the host's were stopped all the same"
    );
}

/// When neither the container's rows nor the host's name a workshop row,
/// the words give the one command that stops every adapter host in the
/// container, and it runs as written: no placeholder a shell takes for a
/// redirection.
#[test]
fn a_way_back_with_no_rows_to_read_names_a_command_that_stops_them_all() {
    for (what, rows) in [
        ("no rows file on the host", false),
        ("a rows file with no workshop row", true),
    ] {
        let (_r, l, h) = host();
        with_adapter_hosts(&l, &h);
        with_workshop_settings(&l);
        if rows {
            with_host_rows(&l, &[]);
        }
        containers(&h, &["workshop"]);
        with_container_adapter_host(&h);
        h.port().exists_as(
            &workshop(),
            Err(MachineFault::Unreachable(Said::new(
                "cannot reach the machine host",
            ))),
        );
        container_rows_unread(&h);
        let e = run(&h, &l, ON_2_2, Some(BACK_TO), true, signed, &mut quiet()).unwrap_err();
        assert_eq!(
            container_stops(&e),
            [EVERY_CONTAINER_HOST.to_owned()],
            "{what}: {e}"
        );
        assert!(!e.contains('<'), "{what}: {e}");
    }
}

/// When 2.1's create has taken the container but its rows cannot be read,
/// the way back names each of its adapter hosts from the host's own rows
/// file, with the command that stops it.
#[test]
fn a_way_back_that_cannot_read_the_containers_rows_names_them_from_the_hosts() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    with_workshop_settings(&l);
    with_host_rows(&l, &WORKSHOP_ROWS);
    containers(&h, &["workshop"]);
    with_container_adapter_host(&h);
    container_rows_unread(&h);
    let e = run(&h, &l, ON_2_2, Some(BACK_TO), true, signed, &mut quiet()).unwrap_err();
    assert!(e.starts_with("upgraded to v2.1.8, but"), "{e}");
    assert!(workshop_create_line(&h).is_some(), "{e}");
    assert!(container_disabled(&h).is_empty());
    let stops: Vec<&str> = e
        .lines()
        .filter_map(|l| l.strip_prefix("  stop it with sudo incus"))
        .filter_map(|c| c.find(" exec workshop -- ").map(|at| &c[at..]))
        .collect();
    let units: Vec<String> = WORKSHOP_ROWS
        .iter()
        .map(|id| {
            format!(" exec workshop -- systemctl disable --now industry-adapter@{id}.service")
        })
        .collect();
    assert_eq!(stops, units, "{e}");
    assert!(!e.contains('<'), "{e}");
}

/// A move that leaves no adapter host behind and cannot tell the container
/// stays as it was: it says so and stays upgraded.
#[test]
fn a_move_within_2_2_that_cannot_tell_the_container_stays_upgraded() {
    let (_r, l, h) = host();
    with_adapter_hosts(&l, &h);
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    released(&h, "v2.2.0-beta.4");
    h.port().exists_as(
        &workshop(),
        Err(MachineFault::Unreachable(Said::new(
            "cannot reach the machine host",
        ))),
    );
    run(
        &h,
        &l,
        ON_2_2,
        Some("v2.2.0-beta.4"),
        true,
        signed,
        &mut quiet(),
    )
    .unwrap();
}

/// A host from 2.1 with the old secret alone, its settings with no app's
/// table: 2.1 loads such settings with a note, so a host can stand so. The
/// upgrade writes the ID into the settings before it unsets the secret, so a
/// run cut at the unset leaves the ID in both places, says how far it came,
/// and the next run ends it. The ID is read then, also from the table under
/// its old name, which 2.1's own program writes when it runs the upgrade.
#[test]
fn a_cut_at_the_unset_leaves_a_2_1_host_its_app_id() {
    let (_r, l, h) = host();
    without_github(&l);
    let toml = l.settings().join("industry.toml");
    let id = || {
        let s = settings::load(&l.settings()).unwrap();
        settings::app_id(&s)
    };
    assert!(id().is_err(), "the host starts with no app");
    let layer = format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets());
    h.answer("systemd-creds decrypt", 0, &layer);
    h.answer_containing("settings check", 0, "");
    h.answer("systemd-creds encrypt", 1, "");
    let mut said = Vec::new();
    let e = run(
        &h,
        &l,
        "2.1.9",
        Some("v9.0.0"),
        false,
        signed,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap_err();
    assert!(h.ran("systemd-creds encrypt"), "cut at the unset: {e}");
    assert!(
        e.contains("the rewrite stopped part way: done industry.toml; not done industry.env"),
        "{e}"
    );
    assert!(
        !said.iter().any(|s| s.contains("removed from")),
        "{said:#?}"
    );
    assert!(
        said.iter()
            .any(|s| s.contains("industry.toml: [adapter] app_id = 123456 added")),
        "{said:#?}"
    );
    assert_eq!(
        id(),
        Ok(123_456),
        "the settings hold the ID before the unset"
    );

    // The next run finds the table and ends the unset. The run clears its
    // work folder with rm, which the fake host only writes down.
    std::fs::remove_dir_all(work(&l)).unwrap();
    work_of_roots(&l);
    h.answer("systemd-creds encrypt", 0, "");
    let (done, said) = said_by(&h, &l, "v9.0.0");
    done.unwrap();
    assert!(
        said.iter()
            .any(|s| s == "INDUSTRY_GITHUB_APP_ID removed from industry.env"),
        "{said:#?}"
    );
    assert_eq!(id(), Ok(123_456));

    // The file as 2.1's own program leaves it.
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, as_1_x(&text)).unwrap();
    assert!(as_1_x(&text).contains("[github]\napp_id = 123456"));
    assert_eq!(id(), Ok(123_456));
}
