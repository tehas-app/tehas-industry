//! Whether the way to a version is open, asked before anything of the host
//! moves: a release that lacks a part of its adapter is not installed, and a
//! factory that names an upstream does not go below 2.2 by itself.
//!
//! A release is judged by its own console, the program that knows what it
//! carries: install.sh asks it with `console update featured` before its first
//! copy, and an update asks the same of the target before it moves current. No
//! version below 2.2 is judged, so the way back to one stays open.

use super::{release, root, timed};
use std::fs;
use std::path::Path;
use tehas_core::{features, sum, version};

const LIMIT: u32 = 120;
const SAID: usize = 64 * 1024;

/// The first version whose releases carry the whole adapter, and which a
/// factory that names an upstream can go to by itself.
const WHOLE_SINCE: &str = "v2.2.0";

/// What a person does about a release tree that is not whole.
pub(super) const CURE: &str = "; remove this unpacked tree (the running programs are copies and go on), then unpack the release anew from its tarball or let tehas update --to its version download it again, or install another release";

/// The version the host runs: the tree current names, else its checkout.
pub(super) fn running(host: &super::Host) -> Option<String> {
    let current = host.current();
    let tree = if current.exists() {
        current
    } else {
        host.checkout()
    };
    super::tree::named(&tree)
}

/// Whether `tag` is of a line before 2.2. A prerelease is of its release's line.
fn below(tag: &str) -> bool {
    let of = version::prerelease(tag).map_or(tag, |(of, _, _)| of);
    release::older(of, WHOLE_SINCE)
}

/// A tree as a release unpacks it, by the marks install.sh reads: a VERSION,
/// and no source to build from.
pub(super) fn is_release(tree: &Path) -> bool {
    !tree.join("console").is_dir() && tree.join("VERSION").is_file()
}

/// What the release at `tree` lacks of the adapter it pins, None when the
/// component, its table and its operations stand, and the first two are the
/// ones its own pin and entry name; the adapter host holds each operation to
/// the entry when it loads them. The kit is judged beside it (src/update/host.rs).
pub(super) fn lacks(tree: &Path) -> Option<String> {
    let parts = [
        (features::ADAPTER_COMPONENT, "adapter component"),
        (features::ADAPTER_ROUTES, "adapter route table"),
        (features::ADAPTER_OPERATIONS, "table of adapter operations"),
    ];
    let at = |file: &str| tree.join("libexec").join(file);
    if let Some((file, what)) = parts.into_iter().find(|(file, _)| !at(file).is_file()) {
        return Some(format!("this release carries no {what}, libexec/{file}"));
    }
    let read = |file: &Path| {
        fs::read(file).map_err(|e| format!("{} of this release: {e}", file.display()))
    };
    let held = || {
        let pin = read(&tree.join(features::ADAPTER_PIN_FILE))?;
        let component = sum::sha256_hex(&read(&at(features::ADAPTER_COMPONENT))?);
        let (routes, _) = features::release_routes_sha256(
            &String::from_utf8_lossy(&pin),
            &read(&tree.join(features::PLUGINS_DEFAULT))?,
            &component,
        )?;
        match sum::sha256_hex(&read(&at(features::ADAPTER_ROUTES))?) == routes {
            true => Ok(()),
            false => Err(format!(
                "libexec/{} is not the route table this release's entry names",
                features::ADAPTER_ROUTES
            )),
        }
    };
    held().err()
}

/// Whether the release unpacked at `tree` is whole, by its own console: else
/// the status of the update and its words. One that gives no list is asked
/// again by its own install.sh, before the first copy.
pub(crate) fn whole(tree: &Path, target: &str) -> Result<(), (u8, String)> {
    if below(target) {
        return Ok(());
    }
    let mut ask = timed(LIMIT, tree.join("libexec/console"));
    ask.args(["update", "featured"]).arg(tree);
    let (rc, said, _) = crate::store::merged_up_to(&mut ask, SAID);
    let lacking = said.lines().filter(|_| rc == 0).find_map(|line| {
        let (kind, why) = line.strip_prefix("refused ")?.split_once(' ')?;
        // `adapter` is the word of a 2.2 that would have gone on without it.
        matches!(kind, "adapter" | "tree" | "kit").then_some(why)
    });
    let Some(why) = lacking else {
        return Ok(());
    };
    let why = why.strip_suffix(CURE).unwrap_or(why);
    Err((
        78,
        format!(
            "release: {target} is not whole: {why}; nothing was switched\nrelease: remove {} and run tehas update --to {target} again, which downloads it anew, or name another release with --to",
            tree.display()
        ),
    ))
}

/// Why a factory that names an upstream does not go to `to`, None for a
/// version that it can. Its industry runs this same update and pushes the
/// upstream's lines before it for as long as its settings name the client
/// pair, so the pair goes out first. The install.sh of a 2.1 holds
/// instance.env to root's unit, which still names the upstream then, so root
/// takes it out between two runs of the industry: the first gives the factory
/// its App key, and the host has to find that before its upstream goes.
pub(super) fn back(to: &str, now: Option<String>) -> Option<String> {
    let head = format!("tehas update: {to} is older than v2.2, and instance.env names an upstream (TEHAS_ADAPTER_UPSTREAM): its industry takes such a factory back; nothing was changed\n");
    if !below(to) {
        return None;
    }
    if release::older(to, "v2.0.0-rc.1") {
        return Some(format!(
            "{head}tehas update: no industry takes a factory below v2.0.0; name a later version"
        ));
    }
    Some(format!(
        "{head}tehas update: 1. on the host of the industry: take adapter_client_cert and adapter_client_key out of factories/<project>/factory.toml and commit that, then run: industry factory upgrade <project> --tag {to}\n\
         tehas update: 2. that run gives the factory the key of the adapter's app and stops. On the factory's machine, root runs these lines: the bootstrap.sh of the version that runs takes the upstream's credentials off the adapter host, and the one of {to} takes the upstream off root's unit (without --upstream direct the unit keeps it). Both run, and where one ends with a fault its own last line says which: mend what the first part names, then run the same line again. A first part that only names what this host does not give the plugins has done its work and needs no second run. Then put the copy of the state store back that the stop names:\n{}\n\
         tehas update: 3. commit the change of factories/<project>/factory.toml that the first run left, which names {to}: the command refuses a checkout with it uncommitted. Then run the command of the industry again. While the two settings are still there it ends here too, and leaves the factory drained",
        root::upstream_off(now, to)
    ))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{dir, Dir};
    use super::super::{Host, Plan};
    use super::*;
    use std::process::Command;
    use tehas_ports::{fake, Actor, Caller, Site};

    /// A plain update of the child's host, ended with its status.
    #[test]
    fn the_plain_child() {
        let Some(home) = std::env::var_os("TEHAS_WAY_LAW") else {
            return;
        };
        let world = fake::World::new()
            .release("v2.1.0", &[])
            .release("v2.1.4", &[]);
        let site = |by: &Actor, _: &str, _| {
            fake::FakeSite::new(&world).code_host(by, Caller::new("update"))
        };
        let host = Host {
            home: home.into(),
            image: "tehas/pi-rukas:uid1000".to_string(),
            from: "release".to_string(),
        };
        let rc = release::go(&site, &host, None, &mut Plan::default());
        std::process::exit(rc.into());
    }

    #[test]
    fn a_plain_update_takes_no_checkout_behind_an_upstream_below_2_2() {
        let run = |upstream: &str| {
            let d = dir("way-plain");
            let r = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "update::way::tests::the_plain_child",
                    "--nocapture",
                ])
                .env("TEHAS_WAY_LAW", d.0.path())
                .env("TEHAS_HOME", d.0.path())
                .env("TEHAS_RELEASE_REPO", "acme/widget")
                .env("TEHAS_ADAPTER_UPSTREAM", upstream)
                .env(
                    "TEHAS_ADAPTER_UPSTREAM_CERT",
                    "/etc/tehas/upstream/adapter.crt",
                )
                .env(
                    "TEHAS_ADAPTER_UPSTREAM_CERT_KEY",
                    "/etc/tehas/upstream/adapter.key",
                )
                .output()
                .unwrap();
            let said = [r.stdout, r.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
            (r.status.code(), said.concat(), d)
        };
        let (rc, said, d) = run("https://adapter.example.org");
        assert_eq!(rc, Some(78), "{said}");
        assert!(said.contains("v2.1.4 is older than v2.2"), "{said}");
        assert!(!d.0.join("versions").exists() && !d.0.join("current").exists());
        // One that names none goes on to the download.
        let (_, said, _d) = run("direct");
        assert!(said.contains("newest v2.1.4"), "{said}");
        assert!(!said.contains("is older than v2.2"), "{said}");
    }

    #[test]
    fn a_prerelease_of_2_2_is_no_way_back_and_every_version_before_it_is() {
        for to in ["v1.4.1", "v0.32.0", "v2.0.0-beta.3"] {
            let said = back(to, None).unwrap_or_else(|| panic!("{to} was let through"));
            assert!(
                said.contains("no industry takes a factory below v2.0.0"),
                "{said}"
            );
            assert!(!said.contains("factory upgrade"), "{said}");
        }
        for to in ["v2.1.4", "v2.1.0-rc.1", "v2.0.0", "v2.0.0-rc.1"] {
            let said = back(to, None).unwrap_or_else(|| panic!("{to} was let through"));
            assert!(
                said.contains(&format!("industry factory upgrade <project> --tag {to}")),
                "{said}"
            );
        }
        for to in [
            "v2.2.0-alpha.1",
            "v2.2.0-rc.2",
            "v2.2.0",
            "v2.10.0",
            "v3.0.0",
        ] {
            assert_eq!(back(to, None), None, "{to}");
        }
        // A number no machine word holds is compared all the same.
        assert_eq!(back("v99999999999999999999.0.0", None), None);
    }

    /// A target whose own console answers `featured` with `body`.
    fn target(name: &str, body: &str) -> Dir {
        let d = dir(name);
        let console = d.file("libexec/console", "");
        let asked = "[ \"$1 $2 $3/libexec/console\" = \"update featured $0\" ] || exit 64";
        tehas_core::testing::write_exe(console, format!("#!/bin/sh\n{asked}\n{body}\n")).unwrap();
        d
    }

    #[test]
    fn a_target_whose_console_names_a_missing_part_is_refused_with_the_cure() {
        for kind in ["adapter", "tree", "kit"] {
            let d = target(
                "way-lacks",
                &format!("echo 'program x'; echo 'refused {kind} no part{CURE}'"),
            );
            let (rc, said) = whole(d.0.path(), "v2.2.0-rc.1").unwrap_err();
            assert_eq!(rc, 78);
            assert_eq!(
                said,
                format!(
                    "release: v2.2.0-rc.1 is not whole: no part; nothing was switched\nrelease: remove {} and run tehas update --to v2.2.0-rc.1 again, which downloads it anew, or name another release with --to",
                    d.0.path().display()
                )
            );
            // A 2.1 says the same of the table it never carried.
            assert_eq!(whole(d.0.path(), "v2.1.4"), Ok(()));
        }
    }

    #[test]
    fn a_whole_target_and_one_that_gives_no_list_go_on() {
        for body in [
            "echo 'program tehas-adapter'",
            "echo 'refused adapter x'; exit 64",
        ] {
            let d = target("way-whole", body);
            assert_eq!(whole(d.0.path(), "v2.2.0"), Ok(()), "{body}");
        }
        assert_eq!(whole(dir("way-none").0.path(), "v2.2.0"), Ok(()));
    }
}
