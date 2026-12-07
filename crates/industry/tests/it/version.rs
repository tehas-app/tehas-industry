//! This program's version, the binary's: what `industry version` prints,
//! and what main.rs and the host's commands give the crates that install or
//! compare a release, whose own crates are 0.1.0.

/// `industry version` prints this, the host's release, so it must be a tag
/// `queue::milestone::is_tag` takes.
#[test]
fn the_version_command_prints_the_release_tag() {
    let tag = industry::tag();
    assert_eq!(tag, format!("v{}", env!("CARGO_PKG_VERSION")));
    assert!(queue::milestone::is_tag(&tag), "{tag}");
}

/// main.rs gives create, the upgrade and Obeya this program's version,
/// `industry::version()`, the one of the binary's crate: the code that
/// writes it left this crate (I7), and its own crate's version is 0.1.0.
#[test]
fn main_gives_the_installs_this_programs_version() {
    let main = include_str!("../../src/main.rs");
    let given = "industry::version()";
    for call in [
        "provision::create::create(",
        "lifecycle::Upgrade {",
        "service_containers::obeya::create(",
    ] {
        let at = main
            .find(call)
            .unwrap_or_else(|| panic!("main.rs has no {call}"));
        let end = at + main[at..].find(['}', ';']).unwrap();
        assert!(
            main[at..end].contains(given),
            "{call} is not given {given}: {}",
            &main[at..end]
        );
    }
}

/// The pin of the pair (tehas-industry#2105) has one owner, this crate,
/// beside the version code; main gives create both this program's version
/// and the exact obeya release it runs, and the pin is a tag.
#[test]
fn main_gives_create_the_pinned_obeya() {
    assert!(queue::milestone::is_tag(industry::COMPATIBLE_OBEYA));
    let main = include_str!("../../src/main.rs");
    let at = main
        .find("service_containers::obeya::create(")
        .expect("main.rs has no service_containers::obeya::create(");
    let end = at + main[at..].find(['}', ';']).unwrap();
    assert!(
        main[at..end].contains("industry::COMPATIBLE_OBEYA"),
        "obeya::create is not given the pin: {}",
        &main[at..end]
    );
}

/// The pair's Obeya is v1.1.0-beta.2, a release of tehas-obeya that serves
/// the annex door (tehas-obeya#473; an older Obeya than v1.1.0-beta.1 asks
/// `/obeya/...` with 2.0's key header, which this industry answers no more)
/// and the first whose vipune memory works (tehas-obeya#272).
#[test]
fn the_pinned_obeya_serves_the_annex_door_and_a_working_vipune_memory() {
    assert_eq!(industry::COMPATIBLE_OBEYA, "v1.1.0-beta.2");
}

/// `industry upgrade` compares a release with this program's version, the
/// binary's: the host's commands give `upgrade::run` `crate::version()`.
#[test]
fn the_upgrade_is_given_this_programs_version() {
    let cli = include_str!("../../src/host/cli.rs");
    let at = cli
        .find("upgrade::run(")
        .expect("cli.rs has no upgrade::run(");
    let end = at + cli[at..].find(';').unwrap();
    assert!(
        cli[at..end].contains("crate::version()"),
        "upgrade::run is not given crate::version(): {}",
        &cli[at..end]
    );
}
