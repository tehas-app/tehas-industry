//! Releases: the names of their files, industry's own key, and `bootstrap`.
//! The check of a signature with a given key is provision's, and its tests
//! are there (provision's tests/it/release.rs).

use crate::common::line;
use std::path::Path;

use industry_host::{PUBLIC_KEY, verify};
use industry_host::{bootstrap_install_steps as install_steps, init_command};
use provision::layout::{
    annex_files, annex_requires, arch, files, is_key, tehas_front, tehas_tarball,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

#[test]
fn arch_maps_uname() {
    assert_eq!(arch("x86_64\n").unwrap(), "x86_64");
    assert_eq!(arch("aarch64").unwrap(), "aarch64");
    assert_eq!(arch("arm64").unwrap(), "aarch64");
    assert!(arch("riscv64").is_err());
}

#[test]
fn files_follow_the_release_names() {
    assert_eq!(
        files("v0.2.0", "aarch64"),
        [
            "industry-v0.2.0-linux-aarch64.tar.gz",
            "industry-v0.2.0-linux-aarch64.tar.gz.sha256",
            "industry-v0.2.0-linux-aarch64.tar.gz.minisig",
        ]
    );
}

#[test]
fn tehas_s_files_follow_its_release_names() {
    assert_eq!(tehas_tarball("v2.1.0"), "tehas-v2.1.0-linux-x86_64.tar.gz");
    assert_eq!(tehas_front("v2.1.0"), "tehas-front-v2.1.0-linux-x86_64");
}

#[test]
fn the_release_key_is_not_the_test_key() {
    let e = verify(
        fixture("release.txt").as_bytes(),
        &fixture("release.txt.minisig"),
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    );
    assert!(
        e.is_err(),
        "a file signed by the test key passes only with the test key"
    );
}

/// The key `verify` holds a release to reads as a minisign public key.
#[test]
fn the_release_key_is_a_key() {
    assert!(is_key(PUBLIC_KEY));
}

#[test]
fn obeya_files_follow_its_release_names() {
    assert_eq!(
        annex_files("tehas-obeya", "v0.1.0", "x86_64"),
        [
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz",
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz.sha256",
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz.minisig",
        ]
    );
}

/// One declaration per tag, not per architecture: the file Obeya's release
/// workflow writes from `tehas-obeya requires --json`, and its signature.
#[test]
fn obeya_requires_follow_its_release_names() {
    assert_eq!(
        annex_requires("tehas-obeya", "v0.1.0"),
        [
            "tehas-obeya-v0.1.0-requires.json",
            "tehas-obeya-v0.1.0-requires.json.minisig",
        ]
    );
}

#[test]
fn bootstrap_never_puts_a_secret_in_argv() {
    let steps = install_steps(
        "root@factory-host",
        "v0.2.0",
        "x86_64",
        Path::new("/tmp/d"),
        None,
    )
    .unwrap();
    for s in &steps {
        assert!(s.env.is_empty() && s.stdin.is_none(), "{}", s.what);
        assert!(
            !line(s).args.iter().any(|a| a.contains("TOKEN")),
            "{}",
            s.what
        );
    }
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect();
    assert_eq!(
        lines,
        [
            "scp -q /tmp/d/industry-v0.2.0-linux-x86_64.tar.gz root@factory-host:/tmp/industry-v0.2.0.tar.gz",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v0.2.0.tar.gz -C /usr/local/bin \
             industry industry-gateway industry-workshop industry-mcp industry-millwright \
             industry-adapter-files",
            "ssh root@factory-host sudo install -d -m 0755 /usr/local/share/industry",
            "ssh root@factory-host sudo rm -rf /usr/local/share/industry/skills",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v0.2.0.tar.gz -C /usr/local/share/industry skills",
            "ssh root@factory-host rm -f /tmp/industry-v0.2.0.tar.gz",
        ]
    );
}

#[test]
fn bootstrap_runs_init_on_a_terminal() {
    assert_eq!(
        init_command("root@factory-host", None).join(" "),
        "-t root@factory-host sudo /usr/local/bin/industry init"
    );
    assert_eq!(
        init_command("root@factory-host", Some("/tmp/industry-preseed.toml")).join(" "),
        "-t root@factory-host sudo /usr/local/bin/industry init --preseed /tmp/industry-preseed.toml"
    );
    let with = install_steps(
        "root@factory-host",
        "v0.2.0",
        "x86_64",
        Path::new("/tmp/d"),
        Some(Path::new("answers.toml")),
    )
    .unwrap();
    assert!(with.iter().any(|s| line(s).args.join(" ")
        == "-q answers.toml root@factory-host:/tmp/industry-preseed.toml"));
}

/// A file of the repository, from this crate.
fn repo_file(path: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path),
    )
    .unwrap()
}

fn sorted(names: impl IntoIterator<Item = impl Into<String>>) -> Vec<String> {
    let mut v: Vec<String> = names.into_iter().map(Into::into).collect();
    v.sort();
    v
}

#[test]
fn the_release_programs_list_reads_and_names_each_program_once() {
    let programs = industry_host::programs().unwrap();
    let names = sorted(programs.iter().map(|(p, _)| *p));
    let mut unique = names.clone();
    unique.dedup();
    assert_eq!(names, unique, "a program named twice");
    assert!(programs.iter().any(|(p, _)| *p == "industry"));
}

/// The upgrade puts in place every program of the release a host runs, and
/// no other: a program packed for a host is never left out of an upgrade.
#[test]
fn the_upgrade_puts_in_place_the_programs_the_release_gives_a_host() {
    assert_eq!(
        sorted(industry_host::upgrade::programs().unwrap()),
        sorted(industry_host::host_programs().unwrap()),
    );
}

/// The packer stages each program of the list, by the name the list gives.
#[test]
fn the_packer_stages_the_programs_of_the_list() {
    let script = repo_file("scripts/pack-release.sh");
    let staged = sorted(script.lines().filter_map(|l| {
        let l = l.trim();
        l.starts_with("install -m 0755 ")
            .then(|| l.rsplit_once("\"$stage/")?.1.strip_suffix('"'))
            .flatten()
    }));
    let listed = sorted(
        industry_host::programs()
            .unwrap()
            .into_iter()
            .map(|(p, _)| p),
    );
    assert_eq!(staged, listed);
    assert!(
        script.contains("crates/industry/src/release-programs"),
        "the packer reads the list it packs by"
    );
}

/// `deploy/install` runs on a host before industry is there, so it carries
/// its own copy of the host's programs: this holds it to the list.
#[test]
fn the_install_script_installs_the_programs_of_a_host() {
    let install = repo_file("deploy/install");
    let line = install
        .lines()
        .find_map(|l| l.strip_prefix("PROGRAMS=\""))
        .and_then(|l| l.strip_suffix('"'))
        .expect("a PROGRAMS line in deploy/install");
    assert_eq!(line, industry_host::host_programs().unwrap().join(" "));
}

/// The programs the host's own code runs or pushes into the workshop's
/// container from the host are programs the release gives a host: a name
/// added there and not to the list would be neither installed nor upgraded.
#[test]
fn the_programs_the_host_runs_are_in_the_list() {
    let host = industry_host::host_programs().unwrap();
    for p in &service_containers::workshop::PROGRAMS {
        assert!(host.contains(p), "{p} is not a host program of the list");
    }
}

/// The programs of 2.0.2's list that its upgrade puts on a host, in order.
pub fn host_programs_of_2_0() -> Vec<String> {
    fixture("release-programs-2.0")
        .lines()
        .filter_map(|l| l.strip_suffix(" host"))
        .map(str::to_owned)
        .collect()
}

/// The upgrade of 2.0 installs every host program its own list names from
/// the release it moves to, and stops when one is not there (#2868).
#[test]
fn the_release_carries_every_host_program_of_the_last_2_0_release() {
    let packed: Vec<&str> = industry_host::programs()
        .unwrap()
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    let of_2_0 = host_programs_of_2_0();
    assert!(of_2_0.iter().any(|p| p == "industry"), "{of_2_0:?}");
    for p in of_2_0 {
        assert!(
            packed.contains(&p.as_str()),
            "{p} is not in the release, and an upgrade from 2.0 installs it"
        );
    }
}

/// A stub of a program that is gone is in the release and on no host:
/// neither installed nor upgraded, and taken away where an older industry
/// put it.
#[test]
fn a_program_that_is_gone_is_no_hosts() {
    let gone: Vec<&str> = industry_host::programs()
        .unwrap()
        .into_iter()
        .filter(|(_, g)| *g == industry_host::Goes::Gone)
        .map(|(p, _)| p)
        .collect();
    assert_eq!(gone, ["industry-wizard"]);
    let host = industry_host::host_programs().unwrap();
    let r = testing::TestDir::new("industry-gone");
    let l = provision::layout::Layout::under(&r);
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in gone {
        assert!(!host.contains(&p), "{p}");
        std::fs::write(l.bin().join(p), "a stub").unwrap();
        industry_host::init::take_away_left_behind(&l, &host, &mut |_| {});
        assert!(!l.bin().join(p).exists(), "{p} stays on the host");
    }
}

/// The adapter hosts: the rows, the identifiers, the certificates, the rows
/// file, the order `init` stands them in, the units, what the check says,
/// and the pack's one tar.
mod adapter_hosts {
    use super::*;
    use crate::common;
    use provision::layout::Layout;
    use provision::{GuestPath, MachineName, Target};

    /// `from`'s tree under `to`.
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let t = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy(&e.path(), &t);
            } else {
                std::fs::copy(e.path(), &t).unwrap();
            }
        }
    }

    /// The example's settings under a folder of their own, every factory at
    /// `tag`.
    fn example(
        what: &str,
        tag: &str,
    ) -> (testing::TestDir, std::path::PathBuf, settings::Settings) {
        let d = testing::TestDir::new(what);
        let at = d.path().join("settings");
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
            &at,
        );
        for f in std::fs::read_dir(at.join("factories")).unwrap() {
            let dir = f.unwrap().path();
            let toml = dir.join("factory.toml");
            let text = std::fs::read_to_string(&toml).unwrap();
            let text: String = text
                .lines()
                .filter(|l| !l.starts_with("tag ="))
                .map(|l| format!("{l}\n"))
                .collect();
            std::fs::write(&toml, format!("tag = \"{tag}\"\n{text}")).unwrap();
        }
        let s = match settings::load(&at) {
            Ok(s) => s,
            Err(e) => panic!("the example does not load: {e}"),
        };
        (d, at, s)
    }

    fn named<'a>(settings: &'a str) -> settings::view::Named<'a> {
        settings::view::Named {
            settings,
            backlog: Some("acme/backlog"),
            components: &["acme/components", "acme/parts"],
        }
    }

    /// The host's rows are every factory's repository and the settings
    /// repository; the workshop's add the backlog and the components the
    /// caller names, each repository one row, no row twice.
    #[test]
    fn the_rows_hold_the_settings_and_what_the_caller_names() {
        let (_d, _at, s) = example("adapter-rows", "v2.2.0");
        let host =
            settings::view::rows(&s, settings::view::Place::Host, &named("acme/settings")).unwrap();
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        assert_eq!(
            repos,
            ["example-org/acme-web", "acme/settings"],
            "{repos:?}"
        );
        assert!(host.iter().all(|r| r.place == settings::view::Place::Host));
        let work =
            settings::view::rows(&s, settings::view::Place::Workshop, &named("acme/settings"))
                .unwrap();
        let repos: Vec<&str> = work.iter().map(|r| r.repository.as_str()).collect();
        for want in [
            "acme/settings",
            "acme/backlog",
            "acme/components",
            "acme/parts",
        ] {
            assert!(
                repos.contains(&want),
                "{want} is no workshop row: {repos:?}"
            );
        }
        let mut ids: Vec<&str> = work.iter().map(|r| r.id.as_str()).collect();
        let before = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), before, "a repository stands twice");
    }

    /// The same repository at two places is two rows with two identifiers.
    #[test]
    fn one_repository_at_two_places_is_two_rows() {
        let id = settings::view::row_id(settings::view::Place::Host, "acme/settings");
        let other = settings::view::row_id(settings::view::Place::Workshop, "acme/settings");
        assert_ne!(id.as_str(), other.as_str());
    }

    /// The identifier of a row is the first eight lower case hex digits of
    /// the SHA-256 of the place's word, a slash and the lower cased
    /// repository; the credential host's is the same rule over its word.
    #[test]
    fn a_row_identifier_is_eight_hex_of_the_place_and_the_repository() {
        assert_eq!(
            settings::view::row_id(settings::view::Place::Host, "Acme/Repo").as_str(),
            "e304cbd5"
        );
        assert_eq!(
            settings::view::row_id(settings::view::Place::Workshop, "acme/repo").as_str(),
            "22caf8a9"
        );
        assert_eq!(settings::view::credential_row().as_str(), "e265b6f5");
        let id = settings::view::row_id(settings::view::Place::Host, "example-org/acme-web");
        assert_eq!(id.as_str().len(), 8, "{}", id.as_str());
        assert!(
            id.as_str()
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{}",
            id.as_str()
        );
    }

    /// Two repositories whose rows share one identifier are a settings
    /// error, and the answer names both. `init` answers it with its refusal
    /// exit, 78, as it answers every settings error.
    #[test]
    fn two_rows_that_share_an_identifier_are_refused() {
        let (_d, _at, s) = example("adapter-twins", "v2.2.0");
        let e = settings::view::rows(
            &s,
            settings::view::Place::Host,
            &named("Example-Org/ACME-Web"),
        )
        .expect_err("acme-web and ACME-Web are one row's identifier");
        assert!(e.contains("identifier"), "{e}");
        assert!(
            e.contains("example-org/acme-web") && e.contains("Example-Org/ACME-Web"),
            "{e}"
        );
    }

    /// A repository name that is no `owner/name` never becomes a row.
    #[test]
    fn a_name_that_is_no_repository_is_refused() {
        let (_d, _at, s) = example("adapter-noname", "v2.2.0");
        assert!(
            settings::view::rows(&s, settings::view::Place::Host, &named("no-a-name")).is_err(),
            "a name of no owner was taken for a row"
        );
    }

    /// A certificate stands until its days run low: made once, asked about
    /// every run, and made again only when the check of its days says no.
    #[test]
    fn a_certificate_is_made_once_and_renewed_only_when_its_days_run_low() {
        let r = testing::TestDir::new("adapter-cert");
        let dir = r.path().join("etc");
        let h = common::Host::default();
        let mut said = Vec::new();
        // Nothing stands yet: the probe says no, and openssl makes the pair.
        h.answer("sh -c test -f", 1, "");
        industry_host::adapter::ensure_cert(&h, &dir, "client", "acme", "0600", None, &mut |s| {
            said.push(s.to_owned())
        })
        .unwrap();
        assert_eq!(
            h.count("sh -c openssl req -x509"),
            1,
            "the pair was not made once"
        );
        assert!(
            said.iter().any(|s| s.contains("making a certificate")),
            "{said:?}"
        );
        // It stands with its days: the probe says yes, and nothing is made.
        h.answer("sh -c test -f", 0, "");
        let renewed = industry_host::adapter::ensure_cert(
            &h,
            &dir,
            "client",
            "acme",
            "0600",
            None,
            &mut |_| {},
        )
        .unwrap();
        assert!(!renewed, "a certificate with its days was made again");
        assert_eq!(h.count("sh -c openssl req -x509"), 1);
        // Fewer than four hundred days left: the probe says no again, and
        // the pair is made anew.
        h.answer("sh -c test -f", 1, "");
        let renewed = industry_host::adapter::ensure_cert(
            &h,
            &dir,
            "client",
            "acme",
            "0600",
            None,
            &mut |_| {},
        )
        .unwrap();
        assert!(renewed, "a certificate past its days was left to run out");
        assert_eq!(h.count("sh -c openssl req -x509"), 2);
        // The documented one-liner, a key of the caller's mode, and the
        // ten years the rows outlive.
        let made = h
            .calls
            .borrow()
            .clone()
            .into_iter()
            .find(|c| c.starts_with("sh -c openssl req"))
            .unwrap();
        assert!(
            made.contains("-newkey ec") && made.contains("ec_paramgen_curve:P-256"),
            "{made}"
        );
        assert!(made.contains("-days 3650"), "{made}");
        assert!(made.contains("-subj /CN=acme"), "{made}");
    }

    /// A renewal keeps the old pin for exactly one run: the rows trust both
    /// while an old host still knocks with the key it was given, and only
    /// the new one after that.
    #[test]
    fn a_renewed_pin_keeps_the_old_one_for_one_run() {
        let old = "a".repeat(64);
        let new = "b".repeat(64);
        assert_eq!(
            industry_host::adapter::shift_pins(&[], &new),
            [new.as_str()]
        );
        assert_eq!(
            industry_host::adapter::shift_pins(std::slice::from_ref(&old), &new),
            [new.as_str(), old.as_str()]
        );
        assert_eq!(
            industry_host::adapter::shift_pins(&[new.clone(), old], &new),
            [new.as_str()]
        );
    }

    /// The rows file refuses a key it does not know, whole: a file that
    /// does not read never answers for the rows.
    #[test]
    fn the_rows_file_refuses_a_key_it_does_not_know() {
        let good = industry_host::adapter::RowsDoc {
            listener: industry_host::adapter::Listener {
                name: "adapter.industry.internal".to_owned(),
                port: 8481,
                addresses: vec!["127.0.0.1".to_owned()],
                spki: vec!["a".repeat(64)],
            },
            credential: "e265b6f5".to_owned(),
            client: "e265b6f5".to_owned(),
            also: Vec::new(),
            rows: vec![industry_host::adapter::RowEntry {
                id: "e304cbd5".to_owned(),
                place: "host".to_owned(),
                repository: "acme/repo".to_owned(),
                spki: vec!["b".repeat(64)],
            }],
            factories: Vec::new(),
        };
        let text = industry_host::adapter::render_rows(&good);
        assert_eq!(industry_host::adapter::parse_rows(&text).unwrap(), good);
        for bad in [
            text.replace("\"api\": 1", "\"api\": 1, \"secrets\": []"),
            text.replace(
                "\"repository\": \"acme/repo\"",
                "\"repository\": \"acme/repo\", \"token\": \"x\"",
            ),
            text.replace(
                "\"name\": \"adapter.industry.internal\"",
                "\"name\": \"adapter.industry.internal\", \"ca\": \"x\"",
            ),
            text.replace("\"spki\": [\n", "\"keys\": [\"x\"],\n      \"spki\": [\n"),
        ] {
            assert!(
                industry_host::adapter::parse_rows(&bad).is_err(),
                "a file with a key it does not know read: {bad}"
            );
        }
    }

    /// A rows file that does not read keeps the rows it cannot answer for:
    /// the rows on disk stay what they were.
    #[test]
    fn a_rows_file_that_does_not_read_is_refused_as_a_whole() {
        let r = testing::TestDir::new("adapter-rows-read");
        let l = Layout::under(&r);
        let at = industry_host::adapter::rows_file(&l);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, "{\"api\": 1, \"surprise\": true}").unwrap();
        assert!(
            industry_host::adapter::read_rows(&l).is_err(),
            "a file with an unknown key read"
        );
    }

    /// `init` stands the hosts in the recorded order: the program's folder,
    /// the users, the certificates, the directories and records, the rows
    /// file, the units; systemd reads the units once, and only then does a
    /// row get its word.
    #[test]
    fn the_adapter_hosts_stand_in_the_recorded_order() {
        let (d, at, s) = example("adapter-order", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let h = common::Host::default();
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        h.answer("systemctl is-enabled", 1, "");
        let hosts = industry_host::adapter::sync(
            &h,
            &l,
            &s,
            &settings::view::Named {
                settings: "acme/settings",
                backlog: None,
                components: &[],
            },
            None,
            &mut |_| {},
        )
        .unwrap();
        let calls: Vec<String> = h.calls.borrow().clone();
        let at_call = |want: &str| {
            calls
                .iter()
                .position(|c| c.starts_with(want))
                .unwrap_or_else(|| panic!("no call starting with {want}: {calls:#?}"))
        };
        let user = at_call("useradd");
        let cert = at_call("sh -c openssl req");
        assert!(user < cert, "a certificate was made before the users");
        assert!(
            industry_host::adapter::rows_file(&l).is_file(),
            "no rows file"
        );
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.rows.len(), 2, "{:?}", doc.rows);
        assert_eq!(doc.credential, settings::view::credential_row().as_str());
        // One user per row and the credential host, each with its unit and
        // its drop-in; the sockets' folder is the row's own.
        assert_eq!(h.count("useradd --system"), doc.rows.len() + 1);
        for row in &doc.rows {
            assert!(
                l.units()
                    .join(industry_host::adapter::adapter_unit_name(&row.id))
                    .is_file(),
                "no unit for {}",
                row.repository
            );
            assert!(
                l.units()
                    .join(format!(
                        "{}.d",
                        industry_host::adapter::adapter_unit_name(&row.id)
                    ))
                    .is_dir(),
                "no drop-in for {}",
                row.repository
            );
        }
        // The rows' word is only ever systemd's, on the unit's own name.
        let said: Vec<String> = hosts
            .actions
            .iter()
            .filter(|(_, c)| c.first().is_some_and(|p| p == "systemctl"))
            .map(|(_, c)| c.join(" "))
            .collect();
        assert!(
            said.iter().all(
                |c| c.starts_with("systemctl enable --now industry-adapter@")
                    || c.starts_with("systemctl try-restart industry-adapter@")
            ),
            "systemd was asked to do something else: {said:?}"
        );
    }

    /// The one `daemon-reload` stands before any row's word: `init` reads
    /// the units once for the core and the hosts together.
    #[test]
    fn the_units_are_read_once_before_any_host_starts() {
        let (d, at, _s) = example("adapter-reload", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let a = provision::layout::Answers {
            settings_url: "git@github.com:acme/settings.git".to_owned(),
            settings_dir: None,
            names: None,
        };
        provision::layout::save(&l, &a).unwrap();
        let h = common::Host::default();
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        h.answer("systemctl is-enabled", 1, "");
        industry_host::init::units_only(&h, &l, &mut |_| {}).unwrap();
        assert_eq!(
            h.count("systemctl daemon-reload"),
            1,
            "systemd read the units twice"
        );
        let calls: Vec<String> = h.calls.borrow().clone();
        let reload_at = calls
            .iter()
            .position(|c| c == "systemctl daemon-reload")
            .unwrap();
        let enable_at = calls
            .iter()
            .position(|c| c.starts_with("systemctl enable --now industry-adapter@"))
            .unwrap();
        assert!(reload_at < enable_at, "{calls:#?}");
    }

    /// A row whose unit will not start is said, and the run stops with its
    /// failure: the other rows keep the word they were given.
    #[test]
    fn a_row_that_fails_is_said_and_the_others_still_stand() {
        let (d, at, s) = example("adapter-failure", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let h = common::Host::default();
        h.answer("systemctl is-enabled", 1, "");
        let mut hosts = industry_host::adapter::sync(
            &h,
            &l,
            &s,
            &settings::view::Named {
                settings: "acme/settings",
                backlog: None,
                components: &[],
            },
            None,
            &mut |_| {},
        )
        .unwrap();
        assert!(!hosts.actions.is_empty(), "nothing was asked of systemd");
        let failing = hosts
            .actions
            .iter()
            .find(|(_, c)| {
                c.join(" ")
                    .starts_with("systemctl enable --now industry-adapter@")
            })
            .unwrap()
            .1
            .join(" ");
        h.answer(&failing, 1, "");
        let started = hosts.actions.len();
        industry_host::adapter::sync_start(&h, &mut hosts, &mut |_| {});
        assert_eq!(hosts.failures.len(), 1, "{:?}", hosts.failures);
        assert!(
            hosts.failures[0].contains("industry-adapter@"),
            "{:?}",
            hosts.failures
        );
        let calls: Vec<String> = h.calls.borrow().clone();
        let said = calls
            .iter()
            .filter(|c| c.starts_with("systemctl enable --now industry-adapter@"))
            .count();
        assert_eq!(said, started, "a failing row stopped the rows after it");
    }

    /// A unit names its row, its pinned program and its sockets, and the
    /// drop-in sorts after the one a container image writes for every
    /// service.
    #[test]
    fn a_unit_names_its_row_and_the_drop_in_sorts_after_the_images_drop() {
        let pins = vec!["a".repeat(64)];
        let parts = provision::layout::adapter_unit(&provision::layout::AdapterSpec {
            id: "e304cbd5",
            repo: "acme/repo",
            lib: "/usr/local/lib/industry",
            tag: "v2.2.0-alpha.2",
            login_uid: 999,
            listener: "adapter.industry.internal:8481",
            pins: &pins,
            listener_addresses: &["192.0.2.1".to_owned()],
            extra_env: &[],
            extra_paths: &[],
        });
        assert_eq!(parts.len(), 2, "a unit without its drop-in");
        let (name, text) = &parts[0];
        assert_eq!(name, "industry-adapter@e304cbd5.service");
        for want in [
            "User=tehas-ad-e304cbd5",
            "/usr/local/lib/industry/adapter/v2.2.0-alpha.2/tehas-adapter",
            "Environment=TEHAS_REPO=acme/repo",
            "Environment=TEHAS_ADAPTER_UPSTREAM=https://adapter.industry.internal:8481",
            &format!("Environment=\"TEHAS_ADAPTER_UPSTREAM_SPKI={}\"", pins[0]),
            "ReadWritePaths=/var/lib/tehas/e304cbd5/sock",
            "LoadCredential=upstream-cert:/etc/industry/adapter/e304cbd5/client.pem",
        ] {
            assert!(text.contains(want), "the unit does not say {want}:\n{text}");
        }
        assert!(
            !text.contains("@REPO@") && !text.contains("@ID@"),
            "a mark was left:\n{text}"
        );
        let (dropin, text) = &parts[1];
        assert_eq!(
            dropin,
            "industry-adapter@e304cbd5.service.d/zzzz-tehas.conf"
        );
        assert!(
            text.contains("LoadCredential=upstream-key:/etc/industry/adapter/e304cbd5/client.key")
        );
        assert!(
            "zzz-lxc-service.conf" < provision::layout::ADAPTER_DROPIN_NAME,
            "the image's drop-in sorts after ours, and it would undo ours"
        );
        // The credential host stands without a repository.
        let (name, text) = &provision::layout::adapter_unit(&provision::layout::AdapterSpec {
            id: "e265b6f5",
            repo: "",
            lib: "/usr/local/lib/industry",
            tag: "v2.2.0-alpha.2",
            login_uid: 999,
            listener: "adapter.industry.internal:8481",
            pins: &[],
            listener_addresses: &["192.0.2.1".to_owned()],
            extra_env: &[],
            extra_paths: &[],
        })[0];
        assert_eq!(name, "industry-adapter@e265b6f5.service");
        assert!(
            !text.contains("TEHAS_REPO"),
            "the credential host speaks for a repository"
        );
    }

    /// The check opens every row and says which do not answer; a factory
    /// of 2.2 or later whose machine still holds the App's key fails it,
    /// naming the file.
    #[test]
    fn the_check_names_the_rows_that_do_not_answer_and_a_machine_that_keeps_the_key() {
        let (d, at, s) = example("adapter-check", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let h = common::Host::default();
        let mut hosts = industry_host::adapter::sync(
            &h,
            &l,
            &s,
            &settings::view::Named {
                settings: "acme/settings",
                backlog: None,
                components: &[],
            },
            None,
            &mut |_| {},
        )
        .unwrap();
        industry_host::adapter::sync_start(&h, &mut hosts, &mut |_| {});
        let mut said = Vec::new();
        let _ = industry_host::check_run(&h, &l, &s, &mut |e| said.push(e.to_owned()));
        // No host answers under the test folder: each row is said by name.
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        for row in &doc.rows {
            assert!(
                said.iter()
                    .any(|e| e.contains(&row.repository) && e.contains("does not answer")),
                "{} is not said: {said:?}",
                row.repository
            );
        }
        assert!(
            said.iter()
                .any(|e| e.contains("the credential host") && e.contains("does not answer")),
            "the credential host is not said: {said:?}"
        );
        // The App's key on a 2.2 factory's machine fails the check, named.
        let user = match &s.backend {
            settings::Backend::Incus { user, .. } => user.clone(),
        };
        let path = provision::create::app_key_on_machine(&user);
        let acme = Target::Factory(MachineName::new("acme-web").unwrap());
        h.port().machine(&acme, provision::Presence::Running);
        h.port()
            .file(&acme, &GuestPath::new(&path).unwrap(), b"the App's key");
        let outcome =
            industry_host::check_run(&h, &l, &s, &mut |_| {}).expect_err("a kept key passed");
        assert!(
            outcome
                .iter()
                .any(|f| f.contains("acme-web") && f.contains(&path)),
            "the kept key is not named: {outcome:?}"
        );
        // Without the key the check says nothing about it.
    }

    /// The pack builds the one uncompressed adapter tar from the factory's
    /// tarball and compares every member with the pin, and the package
    /// holds the same members in its adapter folder; the tar is no row of
    /// the release programs list.
    #[test]
    fn the_pack_carries_the_adapter_files_and_compares_each_member_with_the_pin() {
        let pack = repo_file("scripts/pack-release.sh");
        assert!(
            pack.contains("vendor/tehas-adapter.pin"),
            "the pack reads no pin"
        );
        assert!(
            pack.contains("is not the pinned factory tarball"),
            "the pack trusts a name"
        );
        assert!(
            pack.contains("the pin says"),
            "no member is compared with the pin"
        );
        assert!(
            pack.contains("-cf \"$stage/industry-adapter-files\""),
            "no uncompressed tar is built"
        );
        assert!(
            pack.contains("cp -R \"$unpack/$top/libexec\" \"$stage/adapter\""),
            "the package has no adapter folder"
        );
        let programs = fixture("release-programs-2.0");
        assert!(
            !repo_file("crates/industry/src/release-programs").contains("industry-adapter-files"),
            "the adapter tar is a row of the release programs list"
        );
        let _ = programs;
        let install = repo_file("deploy/install");
        assert!(
            install.contains("industry-adapter-files"),
            "deploy/install does not carry the adapter tar to the host"
        );
        let flow = repo_file(".github/workflows/release.yml");
        assert!(
            flow.contains("scripts/fetch-factory-tarball.sh vendor/tehas-adapter.pin vendor/tehas/host/release/minisign.pub"),
            "the workflow does not fetch the factory's files through the script"
        );
        let fetch = repo_file("scripts/fetch-factory-tarball.sh");
        assert!(
            fetch.contains("Trusted comment: tehas"),
            "the fetch does not check what tehas signed"
        );
    }

    /// The pin compiled into the host program reads, and names the tag and
    /// every member; a line it does not know stops it.
    #[test]
    fn the_adapter_pin_reads_and_names_every_member() {
        let pin = industry_host::adapter::parse_pin(industry_host::adapter::ADAPTER_PIN).unwrap();
        assert_eq!(pin.tag, "v2.2.0-alpha.2");
        let members: Vec<&str> = pin.files.keys().map(String::as_str).collect();
        assert_eq!(
            members,
            [
                "adapter/adapter.wasm",
                "adapter/dist/operations.json",
                "adapter/dist/routes.json",
                "tehas-adapter"
            ]
        );
        for hash in pin.files.values() {
            assert_eq!(hash.len(), 64, "{hash}");
            assert!(
                hash.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{hash}"
            );
        }
        assert!(industry_host::adapter::parse_pin("tag v1.0.0\ncurious line\n").is_err());
        assert!(
            industry_host::adapter::parse_pin("file aa libexec/x\n").is_err(),
            "a pin of no tag read"
        );
    }
}
