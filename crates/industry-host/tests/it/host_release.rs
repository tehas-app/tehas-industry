//! Releases: the names of their files, industry's own key, and `bootstrap`.
//! The check of a signature with a given key is provision's, and its tests
//! are there (provision's tests/it/release.rs).

use crate::common::line;
use crate::host_upgrade::{pinned_members, release_package};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use industry_host::{PUBLIC_KEY, adapter, verify};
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

/// The signing step of the release workflow gates on the check's own
/// status and not on the match of the trusted comment alone: the check
/// of each signature with the key in the tree stands apart from the
/// `grep -Fqx` that reads the comment. Piped into the match, a check
/// that fails speaks nothing, and its silence reads as no comment: the
/// step could then sign on past a file it never vouched for.
#[test]
fn the_signing_step_gates_on_the_check_and_not_on_the_match_alone() {
    let flow = repo_file(".github/workflows/release.yml");
    assert!(
        flow.contains("minisign -V -p deploy/minisign.pub -m \"$f\""),
        "the signing step does not check each file with the key in the tree"
    );
    assert!(
        flow.contains("grep -Fqx \"Trusted comment: $word $TAG $name\""),
        "the signing step does not match the trusted comment whole"
    );
    for l in flow.lines() {
        let l = l.trim();
        assert!(
            !(l.contains("minisign -V") && l.contains("grep -Fqx")),
            "the signing step pipes the check into the match, so a failed check reads as no match: {l}"
        );
    }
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
    let staged = script.lines().filter_map(|l| {
        let l = l.trim();
        l.starts_with("install -m 0755 ")
            .then(|| l.rsplit_once("\"$stage/")?.1.strip_suffix('"'))
            .flatten()
    });
    // The pack carries one member of its own beside the programs of the
    // list: the front its pin names, under libexec/front. It stands here
    // alone, and the list stays whole beside it.
    let (fronts, staged): (Vec<_>, Vec<_>) = staged.partition(|s| s.starts_with("libexec/front/"));
    assert_eq!(
        fronts,
        ["libexec/front/tehas-front"],
        "the pack stages the front once"
    );
    let staged = sorted(staged);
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

    /// A settings file with `[[skills]]` repositories answers the host's
    /// rows with each of them among the row names, beside the factories'
    /// and the settings': the lent eye of a skills repository mints
    /// through the row of that repository, so a hidden one needs its row.
    #[test]
    fn the_host_rows_hold_the_skills_repositories_too() {
        let (_d, at, _s) = example("adapter-skill-rows", "v2.2.0");
        let toml = at.join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        std::fs::write(
            &toml,
            format!("{text}\n[[skills]]\nrepo = \"acme/skills\"\nref = \"v1.0.0\"\n[[skills]]\nrepo = \"other/more\"\nref = \"v1.0.0\"\n"),
        )
        .unwrap();
        let s = settings::load(&at).expect("the settings with [[skills]] load");
        let host =
            settings::view::rows(&s, settings::view::Place::Host, &named("acme/settings")).unwrap();
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        for want in [
            "example-org/acme-web",
            "acme/settings",
            "acme/skills",
            "other/more",
        ] {
            assert!(repos.contains(&want), "{want} is no host row: {repos:?}");
        }
        assert!(host.iter().all(|r| r.place == settings::view::Place::Host));
        let mut ids: Vec<&str> = host.iter().map(|r| r.id.as_str()).collect();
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

    /// Two spellings of one repository are one row: the rows dedup over
    /// the lower-cased name, as the identifier does, so a factory and the
    /// settings' other spelling of the same repository stand as one row
    /// and two rows of one identifier never come to pass.
    #[test]
    fn two_spellings_of_one_repository_are_one_row() {
        let (_d, _at, s) = example("adapter-twins", "v2.2.0");
        let host = settings::view::rows(
            &s,
            settings::view::Place::Host,
            &named("Example-Org/ACME-Web"),
        )
        .expect("one repository spelled two ways is not two rows");
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        assert_eq!(repos, ["example-org/acme-web"], "{repos:?}");
        assert!(host.iter().all(|r| r.place == settings::view::Place::Host));
    }

    /// A factory and a `[[skills]]` entry that spell one repository in
    /// another case answer the host's rows once: the rows dedup as the
    /// identifier does, over the lower-cased name, so the host does not
    /// stand twice on one identifier and refuse its own init.
    #[test]
    fn a_factory_and_a_skills_entry_of_one_name_are_one_row() {
        let (_d, at, _s) = example("adapter-case-rows", "v2.2.0");
        let env = at.join("factories/acme-web/instance.env");
        let text = std::fs::read_to_string(&env).unwrap();
        std::fs::write(
            &env,
            text.replace("TEHAS_REPO=example-org/acme-web", "TEHAS_REPO=acme/web"),
        )
        .unwrap();
        let toml = at.join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        std::fs::write(
            &toml,
            format!("{text}\n[[skills]]\nrepo = \"Acme/Web\"\nref = \"v1.0.0\"\n"),
        )
        .unwrap();
        let s = settings::load(&at).expect("the settings load");
        let host =
            settings::view::rows(&s, settings::view::Place::Host, &named("acme/settings")).unwrap();
        let repos: Vec<&str> = host.iter().map(|r| r.repository.as_str()).collect();
        assert_eq!(repos, ["acme/web", "acme/settings"], "{repos:?}");
        assert!(host.iter().all(|r| r.place == settings::view::Place::Host));
        let mut ids: Vec<&str> = host.iter().map(|r| r.id.as_str()).collect();
        let before = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), before, "a repository stands twice");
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
            &common::carried_pin(),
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
        // One user per row, each with its unit and its drop-in; the sockets'
        // folder is the row's own.
        assert_eq!(h.count("useradd --system"), doc.rows.len());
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
                    || c == "systemctl try-restart industry-gateway.service"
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
        industry_host::init::units_only(&h, &l, None, &mut |_| {}).unwrap();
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
            &common::carried_pin(),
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
            &common::carried_pin(),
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
            said.iter().all(|e| !e.contains("the credential host")),
            "the check still says a word about the credential host: {said:?}"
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
            pack.contains("cp -R \"$tarroot\" \"$stage/adapter\""),
            "the package has no adapter folder of the pinned members"
        );
        assert!(
            !pack.contains("cp -R \"$unpack/$top/libexec\""),
            "the pack copies the factory's own programs beside the pinned members"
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
        // The fetch is told which pin it reads (tehas-app/tehas-industry#3106):
        // each call names its kind after OUT, with BASE last.
        assert!(
            flow.contains("scripts/fetch-factory-tarball.sh vendor/tehas-adapter.pin vendor/tehas/host/release/minisign.pub \"$RUNNER_TEMP\" adapter"),
            "the workflow does not fetch the factory's files through the script, told its kind"
        );
        assert!(
            flow.contains("scripts/fetch-factory-tarball.sh vendor/tehas-front.pin vendor/tehas/host/release/minisign.pub \"$RUNNER_TEMP/front\" front"),
            "the workflow does not fetch the front's tarball through the script, told its kind"
        );
        let fetch = repo_file("scripts/fetch-factory-tarball.sh");
        assert!(
            fetch.contains("Trusted comment: tehas"),
            "the fetch does not check what tehas signed"
        );
    }

    /// Sixty-four lower case hex digits of a pin, all one letter.
    fn fake_pin(c: char) -> String {
        (0..64).map(|_| c).collect()
    }

    /// The pin question of one certificate file, and its answer.
    fn pin_answer(h: &common::Host, file: &Path, pin: &str) {
        h.answer(
            &format!("sh -c openssl x509 -pubkey -noout -in {}", file.display()),
            0,
            &format!("SHA256(stdin)= {pin}"),
        );
    }

    /// The answers a rows run gives: no user stands, nothing is enabled,
    /// the listener's certificate answers with `listener` and every row's
    /// client certificate with `row`.
    fn dial_answers(
        h: &common::Host,
        l: &Layout,
        s: &settings::Settings,
        listener: &str,
        row: &str,
    ) {
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        // systemd says the units stand: rows only move when their own
        // pins or files move, which is what these laws vary.
        h.answer("systemctl is-enabled", 0, "");
        pin_answer(
            h,
            &industry_host::adapter::etc(l).join("listener.pem"),
            listener,
        );
        for x in host_rows(s) {
            pin_answer(
                h,
                &industry_host::adapter::cert_dir(l, x.id.as_str()).join("client.pem"),
                row,
            );
        }
    }

    /// The rows of the example at the host's place.
    fn host_rows(s: &settings::Settings) -> Vec<settings::view::Row> {
        settings::view::rows(s, settings::view::Place::Host, &named("acme/settings")).unwrap()
    }

    /// One sync of the example's rows, with nothing to say.
    fn rows_sync(
        h: &common::Host,
        l: &Layout,
        s: &settings::Settings,
    ) -> industry_host::adapter::Sync {
        industry_host::adapter::sync(
            h,
            l,
            s,
            &named("acme/settings"),
            &common::carried_pin(),
            None,
            &mut |_| {},
        )
        .unwrap()
    }

    /// The pins a row's unit dials by, as its unit file says them.
    fn unit_dial(l: &Layout, id: &str) -> String {
        let at = l
            .units()
            .join(industry_host::adapter::adapter_unit_name(id));
        let text = std::fs::read_to_string(&at).unwrap_or_else(|e| panic!("{}: {e}", at.display()));
        let mark = "Environment=\"TEHAS_ADAPTER_UPSTREAM_SPKI=";
        let at = text
            .find(mark)
            .unwrap_or_else(|| panic!("the unit of {id} dials by no pins:\n{text}"));
        text[at + mark.len()..]
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    }

    /// The example with its settings in place and every certificate file
    /// standing, so each pin is read rather than kept empty.
    fn dial_example(
        what: &str,
    ) -> (
        testing::TestDir,
        Layout,
        settings::Settings,
        Vec<settings::view::Row>,
    ) {
        let (d, at, s) = example(what, "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let rows = host_rows(&s);
        std::fs::create_dir_all(industry_host::adapter::etc(&l)).unwrap();
        std::fs::write(
            industry_host::adapter::etc(&l).join("listener.pem"),
            b"the listener's certificate",
        )
        .unwrap();
        for row in &rows {
            let dir = industry_host::adapter::cert_dir(&l, row.id.as_str());
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("client.pem"), b"the row's certificate").unwrap();
        }
        (d, l, s, rows)
    }

    /// Every row's unit dials by the listener pins of its own rows file:
    /// the units and the file must never name the gateway apart, or the
    /// rows dial at a listener their own file does not vouch for.
    #[test]
    fn each_row_unit_dials_by_the_listener_pins_of_its_own_file() {
        let (_d, l, s, _rows) = dial_example("adapter-unit-pins");
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.listener.spki, [fake_pin('a')], "{:?}", doc.listener);
        for row in &doc.rows {
            assert_eq!(
                unit_dial(&l, &row.id),
                doc.listener.spki.join(" "),
                "the unit of {} does not dial by its own file's listener pins",
                row.repository
            );
        }
    }

    /// A renewal of the listener's certificate: the new pin first and the
    /// old kept beside it for exactly one run, in the rows file and in
    /// every unit alike; on the run after it the old pin falls out of both.
    #[test]
    fn a_renewed_listener_moves_the_rows_file_and_the_units_together() {
        let (_d, l, s, _rows) = dial_example("adapter-unit-renewal");
        let h = common::Host::default();
        // The first run: one pin.
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.listener.spki, [fake_pin('a')]);
        for row in &doc.rows {
            assert_eq!(unit_dial(&l, &row.id), doc.listener.spki.join(" "));
        }
        // The renewal: the new pin first, the old kept beside it, once.
        dial_answers(&h, &l, &s, &fake_pin('b'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.listener.spki, [fake_pin('b'), fake_pin('a')]);
        for row in &doc.rows {
            assert_eq!(unit_dial(&l, &row.id), doc.listener.spki.join(" "));
            assert_eq!(row.spki, [fake_pin('e')], "the row's own pin moved");
        }
        // The run after: the old pin has served its one run and is gone.
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(doc.listener.spki, [fake_pin('b')]);
        for row in &doc.rows {
            assert_eq!(unit_dial(&l, &row.id), doc.listener.spki.join(" "));
        }
    }

    /// A row entry keeps its client pin: the rows' own pins stand in the
    /// file's entries, and the units' listener pins never move into them.
    #[test]
    fn a_row_entry_keeps_its_client_pin() {
        let (_d, l, s, _rows) = dial_example("adapter-unit-rowpin");
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        for row in &doc.rows {
            assert_eq!(row.spki, [fake_pin('e')], "the entry of {}", row.repository);
            assert!(
                !row.spki.contains(&doc.listener.spki[0]),
                "a listener pin moved into the entry of {}",
                row.repository
            );
        }
    }

    /// Sync stands units for the rows alone: no unit, no drop-in, no user
    /// and no record of the credential host, and no word of it in any
    /// command. The credential host has left the host.
    #[test]
    fn sync_stands_units_for_the_rows_alone() {
        let (_d, l, s, _rows) = dial_example("adapter-cred-gone");
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        let cred = settings::view::credential_row();
        let unit = industry_host::adapter::adapter_unit_name(cred.as_str());
        assert!(
            !l.units().join(&unit).exists(),
            "a credential unit was stood"
        );
        assert!(
            !l.units().join(format!("{unit}.d")).is_dir(),
            "a credential drop-in was stood"
        );
        assert!(
            !industry_host::adapter::instance_record(&l, cred.as_str()).exists(),
            "a credential record was stood"
        );
        let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
        assert_eq!(
            h.count("useradd --system"),
            doc.rows.len(),
            "a user beyond the rows was made"
        );
        assert!(
            h.calls.borrow().iter().all(|c| !c.contains(cred.as_str())),
            "a command spoke of the credential host: {:?}",
            h.calls.borrow()
        );
    }

    /// A machine that still carries the credential unit loses it: the sync
    /// takes it beside the rows that are gone, its file and its drop-in,
    /// stopped and disabled. Its user may stay.
    #[test]
    fn a_standing_credential_unit_is_stopped_disabled_and_taken_away() {
        let (_d, l, s, _rows) = dial_example("adapter-cred-down");
        let cred = settings::view::credential_row();
        let unit = industry_host::adapter::adapter_unit_name(cred.as_str());
        std::fs::create_dir_all(l.units()).unwrap();
        std::fs::write(l.units().join(&unit), "[Unit]\n").unwrap();
        std::fs::create_dir_all(l.units().join(format!("{unit}.d"))).unwrap();
        std::fs::write(
            l.units().join(format!("{unit}.d/zzzz-tehas.conf")),
            "[Service]\n",
        )
        .unwrap();
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let out = rows_sync(&h, &l, &s);
        let said: Vec<String> = out.actions.iter().map(|(_, c)| c.join(" ")).collect();
        assert!(
            said.iter()
                .any(|c| *c == format!("systemctl disable --now {unit}")),
            "the standing credential unit was not stopped and disabled: {said:?}"
        );
        let cleaned: Vec<String> = out
            .cleanup
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        assert!(
            cleaned.iter().any(|p| p.ends_with(&unit)),
            "the credential unit file stands: {cleaned:?}"
        );
        assert!(
            cleaned.iter().any(|p| p.ends_with(&format!("{unit}.d"))),
            "the credential drop-in folder stands: {cleaned:?}"
        );
        assert!(
            !h.calls.borrow().iter().any(|c| c.starts_with("userdel")),
            "the user was taken away, which may stay"
        );
    }

    /// The operator's own listener certificate is only ever asked: a
    /// nameless one is refused with one line naming the file and what it
    /// lacks, its bytes are never touched, and the rest of the sync goes
    /// on as it did.
    #[test]
    fn the_operators_nameless_certificate_is_refused_untouched() {
        let (d, at, mut s) = example("adapter-operator-cert", "v2.2.0");
        let l = Layout::under(&d);
        std::fs::create_dir_all(l.settings()).unwrap();
        copy(&at, &l.settings());
        let cert = d.path().join("operator.pem");
        // The sync only ever asks this file: its bytes need not be a
        // certificate, and stand as proof that they are never touched.
        let bytes = b"the operator's own bytes, nameless as far as the sync asks".to_vec();
        std::fs::write(&cert, &bytes).unwrap();
        let g = s.gateway.as_mut().unwrap();
        g.adapter_listen = Some("192.0.2.1:8481".parse().unwrap());
        g.adapter_cert = Some(cert.clone());
        g.adapter_cert_key = Some(d.path().join("operator.key"));
        let h = common::Host::default();
        h.answer("id tehas-ad-", 1, "");
        h.answer("sh -c test -f", 1, "");
        h.answer("systemctl is-enabled", 1, "");
        h.answer("sh -c openssl x509 -in", 1, "");
        let out = rows_sync(&h, &l, &s);
        let said: Vec<&String> = out
            .failures
            .iter()
            .filter(|f| f.contains(&cert.display().to_string()))
            .collect();
        assert_eq!(
            said.len(),
            1,
            "the nameless file is not refused by one line: {:?}",
            out.failures
        );
        assert!(
            said[0].contains("subject alternative name"),
            "the refusal does not say what the file lacks: {}",
            said[0]
        );
        assert_eq!(
            std::fs::read(&cert).unwrap(),
            bytes,
            "the operator's file was touched"
        );
        assert!(
            industry_host::adapter::rows_file(&l).is_file(),
            "the sync stopped at the refusal"
        );
    }

    /// The order of a renewal, to the step that bites: the certificate made
    /// again, the rows file written, then the gateway made to serve the new
    /// certificate, and only then the rows. A renewal from the same key
    /// keeps the pin, so the rows file may stand equal byte for byte and
    /// no row rule ever moves the listener, which would answer with the
    /// old bytes until it reloads: its turn still stands in the plan.
    #[test]
    fn the_gateway_is_made_to_serve_the_renewed_listener_certificate() {
        let (_d, l, s, rows) = dial_example("adapter-gateway-order");
        let h = common::Host::default();
        dial_answers(&h, &l, &s, &fake_pin('a'), &fake_pin('e'));
        let _ = rows_sync(&h, &l, &s);
        // A run that makes the certificate again with the same pin: the
        // rows file stands equal byte for byte, and no row moves. Only the
        // gateway's turn can carry the new bytes to the listener.
        let before = std::fs::read(industry_host::adapter::rows_file(&l)).unwrap();
        let out = rows_sync(&h, &l, &s);
        assert_eq!(
            std::fs::read(industry_host::adapter::rows_file(&l)).unwrap(),
            before,
            "the rows file moved on a run that changed no pin"
        );
        let said: Vec<String> = out.actions.iter().map(|(_, c)| c.join(" ")).collect();
        assert!(
            said.contains(&"systemctl try-restart industry-gateway.service".to_owned()),
            "the listener answers with the old bytes: {said:?}"
        );
        assert!(
            said.iter().all(|c| !c.contains("industry-adapter@")),
            "a row moved although nothing of its own changed: {said:?}"
        );
        // A run where a row moves too: the gateway's turn stands before
        // the rows' own words.
        dial_answers(&h, &l, &s, &fake_pin('b'), &fake_pin('e'));
        let first = industry_host::adapter::cert_dir(&l, rows[0].id.as_str()).join("client.pem");
        pin_answer(&h, &first, &fake_pin('f'));
        let out = rows_sync(&h, &l, &s);
        let said: Vec<String> = out.actions.iter().map(|(_, c)| c.join(" ")).collect();
        let at_gateway = said
            .iter()
            .position(|c| c == "systemctl try-restart industry-gateway.service")
            .unwrap_or_else(|| panic!("the listener was never made to serve: {said:?}"));
        let at_row = said
            .iter()
            .position(|c| {
                c.starts_with("systemctl try-restart industry-adapter@")
                    || c.starts_with("systemctl enable --now industry-adapter@")
            })
            .unwrap_or_else(|| panic!("no row was moved: {said:?}"));
        assert!(
            at_gateway < at_row,
            "the rows were told before the listener served: {said:?}"
        );
    }
}

/// The new package carries its members under the one top folder, and the
/// bootstrap reads them from there: the programs out of the top's `bin`
/// into `/usr/local/bin`, the skills out of the top's `skills` into the
/// share folder, and the adapter's files out of the top's `adapter` into
/// the installer folder of the tag: made new, and written by root's own
/// hand alone. Nothing is read from a flat top.
#[test]
fn bootstrap_reads_a_new_release_from_under_its_one_top_folder() {
    let steps = install_steps(
        "root@factory-host",
        "v9.0.0",
        "x86_64",
        Path::new("/tmp/d"),
        None,
    )
    .unwrap();
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect();
    assert_eq!(
        lines,
        [
            "scp -q /tmp/d/tehas-industry-v9.0.0-linux-x86_64.tar.gz root@factory-host:/tmp/industry-v9.0.0.tar.gz",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v9.0.0.tar.gz -C /usr/local/bin \
             --strip-components=2 tehas-industry-v9.0.0/bin/industry \
             tehas-industry-v9.0.0/bin/industry-gateway \
             tehas-industry-v9.0.0/bin/industry-workshop tehas-industry-v9.0.0/bin/industry-mcp \
             tehas-industry-v9.0.0/bin/industry-millwright",
            "ssh root@factory-host sudo install -d -m 0755 /usr/local/share/industry",
            "ssh root@factory-host sudo rm -rf /usr/local/share/industry/skills",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v9.0.0.tar.gz -C /usr/local/share/industry \
             --strip-components=1 tehas-industry-v9.0.0/skills",
            "ssh root@factory-host sudo rm -rf /usr/local/lib/industry/adapter/v9.0.0",
            "ssh root@factory-host sudo install -d -m 0755 /usr/local/lib/industry/adapter/v9.0.0",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v9.0.0.tar.gz \
             -C /usr/local/lib/industry/adapter/v9.0.0 --strip-components=2 \
             tehas-industry-v9.0.0/adapter",
            "ssh root@factory-host rm -f /tmp/industry-v9.0.0.tar.gz",
        ]
    );
}

/// A machine of another kind carries no adapter files: on an arm host the
/// release's adapter folder is read into nothing, and no step names the
/// adapter's folders at all.
#[test]
fn bootstrap_gives_an_arm_host_no_adapter_files() {
    let steps = install_steps(
        "root@factory-host",
        "v9.0.0",
        "aarch64",
        Path::new("/tmp/d"),
        None,
    )
    .unwrap();
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect();
    assert!(
        lines.iter().all(|l| !l.contains("adapter")),
        "the arm host was given adapter files: {lines:#?}"
    );
    // The programs still come from under the top folder.
    assert!(
        lines
            .iter()
            .any(|l| l.contains("--strip-components=2 tehas-industry-v9.0.0/bin/industry ")),
        "{lines:#?}"
    );
}

fn law_path(at: &Path, p: &str) -> PathBuf {
    at.join(p.strip_prefix('/').unwrap_or(p))
}

/// Run the very lines of `steps` on this machine: the scp copy lands under
/// `at` by a plain copy, ssh lines run with host and `sudo` words dropped.
fn run_lines(at: &Path, steps: &[provision::create::Step]) {
    for s in steps {
        let l = line(s);
        let mut w: Vec<String> = match l.program {
            "scp" => {
                let to = law_path(at, l.args[2].split_once(':').unwrap().1);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::copy(&l.args[1], &to).unwrap();
                continue;
            }
            "ssh" => l.args[1..].to_vec(),
            other => panic!("{}: the bootstrap speaks no {other}", s.what),
        };
        w.retain(|x| x != "sudo");
        for x in &mut w {
            if let Some(p) = x.strip_prefix('/') {
                *x = law_path(at, p).display().to_string();
            }
        }
        let mut c = std::process::Command::new(&w[0]);
        let out = c.args(&w[1..]).output().unwrap();
        assert!(out.status.success(), "{}: {} failed", s.what, w.join(" "));
    }
}

/// The law's own pin: a `tag` line and a `file <hex> libexec/<name>` line each.
fn law_pin(body: &[u8]) -> adapter::Pin {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(body);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let carried = adapter::parse_pin(adapter::ADAPTER_PIN).unwrap();
    let mut text = "tag v9.9.9\n".to_owned();
    for n in carried.files.keys() {
        text.push_str(&format!("file {hex} libexec/{n}\n"));
    }
    adapter::parse_pin(&text).unwrap()
}

/// A truly packed release tarball of `tag`'s shape: `pinned_members` of the
/// rig, the packer over the very `adapter_tar`, plus the folders the lines name.
fn packed(tag: &str, arch: &str) -> Vec<u8> {
    if arch != "x86_64" {
        return release_package(tag);
    }
    let mut made = pinned_members(tag);
    let dirs = if provision::layout::release_is_new(tag) {
        let top = provision::layout::top_folder(tag);
        vec![format!("{top}/skills/"), format!("{top}/adapter/")]
    } else {
        vec!["skills/".to_owned()]
    };
    made.extend(dirs.into_iter().map(|d| (d, Vec::new(), 0o755)));
    let ms: Vec<(&str, &[u8], u32)> = made
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    crate::common::release_tar(&ms)
}

/// Pack `tag` for `arch`, run its lines whole under a law folder, and hand
/// back that folder with BIN, SHARE and the installer folder of the tag.
fn law_run(what: &str, tag: &str, arch: &str) -> (testing::TestDir, PathBuf, PathBuf, PathBuf) {
    let r = testing::TestDir::new(what);
    let dl = r.path().join("dl");
    std::fs::create_dir_all(&dl).unwrap();
    let tar = dl.join(provision::layout::tarball(tag, arch));
    std::fs::write(&tar, packed(tag, arch)).unwrap();
    let host = provision::layout::Layout::system();
    let p = |x: &Path| law_path(r.path(), &x.display().to_string());
    let (bin, share, adapter) = (
        p(&host.bin()),
        p(host.skills().parent().unwrap()),
        p(&adapter::program_dir(&host, tag)),
    );
    std::fs::create_dir_all(&bin).unwrap();
    let steps = install_steps("root@factory-host", tag, arch, &dl, None).unwrap();
    run_lines(r.path(), &steps);
    (r, bin, share, adapter)
}

/// Host programs stand at BIN by their own names and nothing else, the skill
/// once at SHARE/skills, not doubled into `skills/skills`.
fn stands_at(d: &Path, share: &Path, extra: &[&str]) {
    let host = industry_host::host_programs().unwrap();
    let mut want: Vec<String> = host.iter().map(|p| p.to_string()).collect();
    want.extend(extra.iter().map(|x| x.to_string()));
    want.sort();
    let mut got = Vec::new();
    for e in std::fs::read_dir(d).unwrap() {
        got.push(e.unwrap().file_name().to_str().unwrap().to_owned());
    }
    got.sort();
    assert_eq!(got, want, "what stands under BIN");
    let sk = share.join("skills/millwright/SKILL.md");
    assert!(sk.is_file(), "no skill at SHARE/skills");
    let dd = share.join("skills/skills");
    assert!(!dd.exists(), "the skills stand doubled");
}

/// The first law of the packed tree, on the disk: the new-shape lines run
/// whole stand every program at BIN by its own name and none under a `bin`
/// under it, the skill once at SHARE/skills, and the adapter's members inside
/// the installer folder `program_dir` names: 0755, the pin's bytes, runnable.
#[test]
fn the_new_shape_lines_stand_their_files_where_the_host_reads_them() {
    let (_r, bin, share, adapter) = law_run("bootstrap-new-shape-runs", "v9.0.0", "x86_64");
    stands_at(&bin, &share, &[]);
    let pin = law_pin(b"the member");
    let holds = adapter::folder_holds(&adapter, &pin);
    assert!(holds, "the installer folder {adapter:?} fails the pin");
    let mode = |at: &Path| at.symlink_metadata().unwrap().permissions().mode();
    let m = mode(&adapter) & 0o777;
    assert_eq!(m, 0o755, "not the 0755 the install stands");
    for name in pin.files.keys() {
        let runs = mode(&adapter.join(name)) & 0o111 != 0;
        let data = name.ends_with(".wasm") || name.ends_with(".json");
        assert_eq!(runs, !data, "{name} runnable is {runs}");
    }
}

/// The flat shape of a tag before the new one, run whole: the named programs
/// land at BIN by their own names, `industry-adapter-files` stands at BIN
/// beside them, and no installer folder stands.
#[test]
fn the_flat_lines_carry_the_adapter_tar_beside_the_programs() {
    let (_r, bin, share, adapter) = law_run("bootstrap-flat-runs", "v2.1.0", "x86_64");
    stands_at(&bin, &share, &[adapter::ADAPTER_FILES]);
    assert!(!adapter.exists(), "no installer folder for the flat shape");
}

/// A machine of another kind on the new shape, run whole: no adapter step ran
/// and no adapter folder of the tag stands at all.
#[test]
fn the_arm_lines_run_no_adapter_step_and_stand_no_folder() {
    let (_r, bin, share, adapter) = law_run("bootstrap-arm-runs", "v9.0.0", "aarch64");
    stands_at(&bin, &share, &[]);
    assert!(!adapter.exists(), "an adapter folder stands on an arm host");
}

/// The flat shape on a machine of another kind: `industry-adapter-files` is
/// carried on x86_64 only, so BIN holds the programs and nothing else.
#[test]
fn the_flat_arm_lines_carry_no_adapter_tar() {
    let (_r, bin, share, adapter) = law_run("bootstrap-flat-arm-runs", "v2.1.0", "aarch64");
    stands_at(&bin, &share, &[]);
    assert!(!adapter.exists(), "no adapter folder for the flat arm");
}
