//! init's machine phase: what it installs and makes, in order, and that a
//! second run finds it done.

use crate::common::{line, unless};
use industry_host::preflight::{Fix, Report};
use industry_host::{PART_PROGRAM, steps, write_fix_files, write_part_link, write_units};
use provision::layout::Layout;
use std::path::Path;

fn report(fixes: &[Fix]) -> Report {
    Report {
        problems: Vec::new(),
        fixes: fixes.to_vec(),
        warnings: Vec::new(),
    }
}

fn lines(fixes: &[Fix]) -> Vec<String> {
    steps(&Layout::system(), &report(fixes), true)
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect()
}

fn root() -> testing::TestDir {
    testing::TestDir::new("industry-host")
}

fn position(lines: &[String], starts: &str) -> usize {
    lines
        .iter()
        .position(|l| l.starts_with(starts))
        .unwrap_or_else(|| panic!("no {starts:?} in {lines:#?}"))
}

#[test]
fn fresh_host_steps_in_order() {
    let l = lines(&[Fix::InstallIncus, Fix::DockerForward]);
    let incus = position(&l, "apt-get install -y -q incus");
    let user = position(&l, "useradd --system");
    let group = position(&l, "usermod -aG incus-admin industry");
    let reload = position(&l, "systemctl daemon-reload");
    let forward = position(&l, "systemctl enable --now industry-forward.service");
    assert!(incus < user && user < group && group < reload && reload < forward);
}

/// The storage is the machine port's, between the tools and the users.
#[test]
fn the_storage_comes_after_the_tools_and_before_the_users() {
    let all = steps(&Layout::system(), &report(&[Fix::InstallIncus]), true);
    let before: Vec<&str> = all.before_storage.iter().map(|s| s.what.as_str()).collect();
    assert_eq!(before.last(), Some(&"git and minisign"), "{before:?}");
    assert!(before.iter().any(|w| w.contains("Incus")), "{before:?}");
    assert_eq!(all.after_storage[0].what, "the industry user");
}

#[test]
fn incus_present_skips_the_repository() {
    let l = lines(&[]);
    assert!(!l.iter().any(|x| x.contains("zabbly")), "{l:#?}");
}

#[test]
fn every_step_that_makes_something_is_skipped_when_it_is_there() {
    let all = steps(&Layout::system(), &report(&[]), true);
    let user = all.iter().find(|s| line(s).program == "useradd").unwrap();
    assert_eq!(unless(user), ("id", "industry".to_owned()));
    let tools = all
        .iter()
        .find(|s| s.what.contains("git and minisign"))
        .unwrap();
    assert!(tools.unless.is_some());
}

/// The host runs no program of a code host: no step installs one, names its
/// package source or asks whether it is there.
#[test]
fn no_step_of_the_machine_names_gh_or_its_source() {
    let all = steps(
        &Layout::system(),
        &report(&[Fix::InstallIncus, Fix::DockerForward, Fix::Ufw]),
        true,
    );
    for s in all.iter() {
        let run = line(s);
        let mut said = format!("{} {} {}", s.what, run.program, run.args.join(" "));
        if let Some((program, args)) = s.unless.as_ref().map(|_| unless(s)) {
            said.push_str(&format!(" {program} {args}"));
        }
        assert!(!said.contains("cli.github.com"), "{said}");
        let words = said.split(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        assert!(words.into_iter().all(|w| w != "gh"), "{said}");
    }
}

#[test]
fn no_network_in_the_machine_phase() {
    let l = lines(&[Fix::InstallIncus, Fix::DockerForward, Fix::Ufw]);
    assert!(!l.iter().any(|x| x.contains("network create")), "{l:#?}");
}

#[test]
fn write_units_twice_changes_nothing() {
    let r = root();
    let l = Layout::under(&r);
    assert!(write_units(&l, &l.settings(), None, &mut || Ok(())).unwrap());
    assert!(!write_units(&l, &l.settings(), None, &mut || Ok(())).unwrap());
    let text = std::fs::read_to_string(l.units().join("industry-loop.service")).unwrap();
    assert!(text.contains(&l.bin().display().to_string()));
    assert!(
        write_units(&l, &l.settings(), Some(&[]), &mut || Ok(())).unwrap(),
        "millwright's units are new"
    );
}

#[test]
fn millwright_unit_names_each_factory_layer_for_this_release() {
    // The previous release's upgrade check wants these lines; dropped in
    // the next release.
    let r = root();
    let l = Layout::under(&r);
    let one = ["acme-web".to_owned()];
    assert!(write_units(&l, &l.settings(), Some(&one), &mut || Ok(())).unwrap());
    let text = std::fs::read_to_string(l.units().join("industry-millwright.service")).unwrap();
    assert!(
        text.contains(
            "\nLoadCredentialEncrypted=millwright.env\nLoadCredentialEncrypted=acme-web.env\n"
        ),
        "{text}"
    );
    assert!(!text.contains("@LAYERS@"), "{text}");
    let other = ["acme-api".to_owned()];
    assert!(
        write_units(&l, &l.settings(), Some(&other), &mut || Ok(())).unwrap(),
        "another factory set changes the unit"
    );
}

#[test]
fn fix_files_never_touch_daemon_json() {
    let r = root();
    let l = Layout::under(&r);
    std::fs::create_dir_all(r.join("etc/docker")).unwrap();
    let mine = "{\"log-driver\":\"journald\"}";
    std::fs::write(r.join("etc/docker/daemon.json"), mine).unwrap();
    assert!(write_fix_files(&l, &[Fix::DockerForward], &mut || Ok(())).unwrap());
    assert!(!write_fix_files(&l, &[Fix::DockerForward], &mut || Ok(())).unwrap());
    assert_eq!(
        std::fs::read_to_string(r.join("etc/docker/daemon.json")).unwrap(),
        mine,
        "a key an older Docker does not know would stop it at its next start"
    );
    assert!(l.units().join("industry-forward.service").exists());
    assert!(
        !write_fix_files(&l, &[Fix::Ufw], &mut || Ok(())).unwrap(),
        "ufw needs no file"
    );
}

#[test]
fn no_reload_when_no_file_changed() {
    let all = steps(&Layout::system(), &report(&[Fix::Ufw]), false);
    assert!(
        !all.iter()
            .any(|s| line(s).args.join(" ") == "daemon-reload")
    );
    assert!(
        all.iter().all(|s| s.unless.is_some()),
        "every step can find itself done: {:#?}",
        all.iter()
            .filter(|s| s.unless.is_none())
            .map(|s| &s.what)
            .collect::<Vec<_>>()
    );
}

/// industry is in incus-admin, which is root on the host, so it never has
/// a login shell, and a host given one by an earlier build loses it.
#[test]
fn the_industry_user_has_no_login_shell() {
    let all = steps(&Layout::system(), &report(&[]), true);
    let user = all.iter().find(|s| line(s).program == "useradd").unwrap();
    assert_eq!(line(user).args.last().map(String::as_str), Some("industry"));
    let at = line(user).args.iter().position(|a| a == "--shell").unwrap();
    assert_eq!(line(user).args[at + 1], "/usr/sbin/nologin");
    assert_eq!(provision::layout::SHELL, "/usr/sbin/nologin");
    let l = lines(&[]);
    let made = position(&l, "useradd --system");
    let back = position(&l, "usermod --shell /usr/sbin/nologin industry");
    assert!(made < back);
    let s = all
        .iter()
        .find(|s| {
            line(s).program == "usermod"
                && line(s).args.first().map(String::as_str) == Some("--shell")
        })
        .unwrap();
    let (check, args) = unless(s);
    assert_eq!(check, "sh");
    assert!(
        args.contains("getent passwd industry | cut -d: -f7)\" = /usr/sbin/nologin"),
        "{args}"
    );
    assert!(
        !l.iter().any(|x| x.ends_with("--shell /bin/sh industry")),
        "{l:#?}"
    );
}

/// sshd runs a forced command through the user's login shell, so the gate's
/// key logs in as a user of its own with a shell, which sudo lets run the
/// gate as industry and nothing else.
#[test]
fn the_gate_user_has_a_shell_and_no_group() {
    let all = steps(&Layout::system(), &report(&[]), true);
    let l = lines(&[]);
    let gate = all
        .iter()
        .find(|s| {
            line(s).program == "useradd"
                && line(s).args.last().map(String::as_str) == Some("industry-gate")
        })
        .unwrap();
    assert_eq!(
        line(gate).args.join(" "),
        "--system --no-create-home --home-dir /var/lib/industry-gate --shell /bin/sh \
         --user-group industry-gate"
    );
    assert_eq!(unless(gate), ("id", "industry-gate".to_owned()));
    assert!(position(&l, "useradd --system") < position(&l, "useradd --system --no-create-home"));
    // Its home is root's, so the account owns nothing on the host, and
    // sshd's StrictModes accepts it.
    let home = position(
        &l,
        "install -d -m 0755 -o root -g root /var/lib/industry-gate",
    );
    assert!(position(&l, "useradd --system --no-create-home") < home);
    for x in &l {
        if x.contains("industry-gate") {
            assert!(
                !x.contains("-G") && !x.contains("incus-admin") && !x.contains("passwd"),
                "never in a group, never a password: {x}"
            );
        }
    }
}

#[test]
fn every_state_directory_is_the_industry_users_at_0750() {
    let l = lines(&[]);
    for part in ["loop", "millwright", "gateway"] {
        position(
            &l,
            &format!("install -d -m 0750 -o industry -g industry /var/lib/industry/state/{part}"),
        );
    }
    // 2.3's industry-fleet had one; a host set up by 2.4 gets none.
    assert!(!l.iter().any(|s| s.contains("state/fleet")), "{l:#?}");
    // Rooted like the rest of the layout, so a test host keeps it inside.
    let under = steps(
        &Layout::under(std::path::Path::new("/tmp/x")),
        &report(&[]),
        true,
    );
    assert!(under.iter().any(|s| line(s).program == "install"
        && line(s).args.last().map(String::as_str)
            == Some("/tmp/x/var/lib/industry/state/gateway")));
}

#[test]
fn tehas_industry_is_a_link_to_industry_made_once() {
    let r = root();
    let l = Layout::under(&r);
    assert!(write_part_link(&l).unwrap());
    let link = l.bin().join(PART_PROGRAM);
    assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("industry"));
    assert!(!write_part_link(&l).unwrap());
}

#[test]
fn a_link_elsewhere_is_pointed_at_industry_and_a_file_is_left() {
    let r = root();
    let l = Layout::under(&r);
    std::fs::create_dir_all(l.bin()).unwrap();
    let link = l.bin().join(PART_PROGRAM);
    std::os::unix::fs::symlink("industry-old", &link).unwrap();
    assert!(write_part_link(&l).unwrap());
    assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("industry"));
    std::fs::remove_file(&link).unwrap();
    std::fs::write(&link, "#!/bin/sh\n").unwrap();
    let e = write_part_link(&l).unwrap_err();
    assert!(e.contains("is not a link to industry"), "{e}");
    assert_eq!(std::fs::read_to_string(&link).unwrap(), "#!/bin/sh\n");
}
