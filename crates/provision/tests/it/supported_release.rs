//! The lowest tehas release industry supports, v2.0.0-alpha.1: industry 2.x
//! manages tehas 2.x only, and a factory whose tag is older is named with the
//! version.

use std::path::Path;

fn example_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example")
}

/// The example, loaded from a copy of its own whose gateway names a
/// listener certificate that reads ([`testing::copy_example`]). Nothing
/// here reads a file after the load, so the folder is left to the runner.
fn example() -> settings::Settings {
    let dir = testing::TestDir::new("supported-release-example");
    testing::copy_example(&example_dir(), &dir, settings::adapter_cert_set);
    let s = settings::load(&dir).unwrap();
    std::mem::forget(dir);
    s
}

fn with_tag(tag: &str) -> settings::Settings {
    let mut s = example();
    s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
    s
}

#[test]
fn the_example_is_in_the_supported_range() {
    assert_eq!(
        provision::lifecycle::unsupported(&example()),
        Vec::<String>::new()
    );
}

#[test]
fn the_lowest_release_and_newer_ones_are_supported() {
    assert_eq!(factory_api::LOWEST, "v2.0.0-rc.1");
    for tag in [factory_api::LOWEST, "v2.0.0-rc.2", "v2.0.0", "v2.1.0"] {
        assert_eq!(
            provision::lifecycle::unsupported(&with_tag(tag)),
            Vec::<String>::new(),
            "{tag}"
        );
    }
}

#[test]
fn an_older_release_is_refused_with_the_lowest_version_named() {
    for tag in [
        "v0.37.0",
        "v0.31.0",
        "v0.29.0",
        "v0.10.2",
        "v1.0.0",
        "v1.2.0-beta.2",
        "v2.0.0-alpha.1",
        "v2.0.0-beta.1",
    ] {
        let said = provision::lifecycle::unsupported(&with_tag(tag));
        assert_eq!(said.len(), 1, "{tag}: {said:?}");
        assert!(
            said[0].starts_with("factories/acme-web/factory.toml"),
            "{said:?}"
        );
        assert!(said[0].contains(tag), "{said:?}");
        assert!(said[0].contains(factory_api::LOWEST), "{said:?}");
    }
}

/// The v2.0.0 prereleases do not order the same: they order by stage, alpha
/// before beta before rc, then by number, and all before v2.0.0. So LOWEST,
/// v2.0.0-rc.1, takes rc.1 and the later rcs, and every prerelease below
/// rc.1 is refused.
#[test]
fn the_v2_prereleases_order_by_stage_then_number() {
    use queue::milestone::Tag;
    assert_eq!(factory_api::LOWEST, "v2.0.0-rc.1");
    let up = [
        "v2.0.0-alpha.0",
        "v2.0.0-alpha.1",
        "v2.0.0-alpha.2",
        "v2.0.0-alpha.10",
        "v2.0.0-beta.0",
        "v2.0.0-beta.1",
        "v2.0.0-rc.1",
        "v2.0.0",
    ];
    for pair in up.windows(2) {
        let (a, b) = (Tag::parse(pair[0]).unwrap(), Tag::parse(pair[1]).unwrap());
        assert!(a < b, "{} orders before {}", pair[0], pair[1]);
    }
    for tag in ["v2.0.0-alpha.0", "v2.0.0-alpha.1", "v2.0.0-beta.1"] {
        let said = provision::lifecycle::unsupported(&with_tag(tag));
        assert_eq!(said.len(), 1, "{tag}: {said:?}");
        assert!(said[0].contains(tag), "{said:?}");
        assert!(
            provision::lifecycle::check_supported(tag).is_err(),
            "{tag} is below LOWEST"
        );
    }
    for tag in [factory_api::LOWEST, "v2.0.0"] {
        assert_eq!(
            provision::lifecycle::unsupported(&with_tag(tag)),
            Vec::<String>::new(),
            "{tag}"
        );
        assert!(provision::lifecycle::check_supported(tag).is_ok(), "{tag}");
    }
}
