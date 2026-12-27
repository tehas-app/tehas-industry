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

/// main.rs gives create, the upgrade and the annex recipe this program's version,
/// `industry::version()`, the one of the binary's crate: the code that
/// writes it left this crate (I7), and its own crate's version is 0.1.0.
#[test]
fn main_gives_the_installs_this_programs_version() {
    let main = include_str!("../../src/main.rs");
    let given = "industry::version()";
    for call in [
        "lifecycle::create_factory(",
        "lifecycle::Upgrade {",
        "service_containers::annex_create(",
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

/// Industry names no Obeya release (tehas-industry#2105, spec section 11.4):
/// main gives create this program's version and the APIs it serves, the one
/// table `api/versions.toml` builds, which a release's declaration must fit.
#[test]
fn main_gives_create_the_served_apis() {
    let main = include_str!("../../src/main.rs");
    let at = main
        .find("service_containers::annex_create(")
        .expect("main.rs has no service_containers::annex_create(");
    let end = at + main[at..].find(['}', ';']).unwrap();
    for given in ["industry::version()", "industry::SERVED_APIS"] {
        assert!(
            main[at..end].contains(given),
            "annex_create is not given {given}: {}",
            &main[at..end]
        );
    }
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

/// `industry bootstrap` takes a release without the programs that came later
/// only when it is older than this program, so it is told this program's tag
/// beside the release's own.
#[test]
fn bootstrap_is_given_this_programs_tag() {
    let cli = include_str!("../../src/host/cli.rs");
    assert_eq!(cli.matches("bootstrap_programs(").count(), 1);
    assert!(cli.contains("bootstrap_programs(tag, arch, &dir, &crate::tag())"));
}
