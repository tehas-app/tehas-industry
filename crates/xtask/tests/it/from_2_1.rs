//! The fixture the hop from 2.1 runs on (tehas-app/tehas-interface#24),
//! checked against the public list of 2.1's settings. It lives with the
//! integration tests, not in the hop's own file: the file names it reads
//! are settings' to name (R1).

/// The settings of a host on 2.1, as the hop copies them.
const FIXTURE: &str = "crates/xtask/tests/fixtures/hop-from-2.1";

/// Every setting of 2.1's public list is in the fixture, so a setting
/// this tree stopped reading stops the hop.
#[test]
fn the_fixture_holds_every_public_setting_of_2_1() {
    let root = xtask::root();
    let dir = root.join(FIXTURE);
    let table = |p: &str| -> toml::Table {
        let text = std::fs::read_to_string(dir.join(p)).unwrap();
        text.parse().unwrap_or_else(|e| panic!("{p}: {e}"))
    };
    let industry = [table(settings::INDUSTRY_FILE)];
    let factories = ["acme-web", "acme-api"].map(|f| table(&settings::factory_file(f)));
    let list = std::fs::read_to_string(root.join("api/surface-2.1.txt")).unwrap();
    let mut seen = 0;
    for name in list.lines().filter_map(|l| l.strip_prefix("setting ")) {
        let (file, rest) = name.split_once(' ').unwrap();
        let tables: &[toml::Table] = if file == settings::INDUSTRY_FILE {
            &industry
        } else {
            &factories
        };
        let (section, key) = match rest.rsplit_once("] ") {
            Some((s, key)) => (s.trim_matches(['[', ']']), key),
            None => ("", rest),
        };
        let path: Vec<&str> = section.split('.').filter(|p| !p.is_empty()).collect();
        let there = tables
            .iter()
            .any(|t| holds(&toml::Value::Table(t.clone()), &path, key));
        assert!(there, "{FIXTURE} has no {name}");
        seen += 1;
    }
    assert!(seen > 90, "{seen} settings in the list");
}

/// Whether `v` has `key` in the section at `path`, where a `<name>`
/// stands for any.
fn holds(v: &toml::Value, path: &[&str], key: &str) -> bool {
    if let Some(rows) = v.as_array() {
        return rows.iter().any(|r| holds(r, path, key));
    }
    let Some(t) = v.as_table() else {
        return false;
    };
    match path {
        [] => t.contains_key(key),
        [p, rest @ ..] if p.starts_with('<') => t.values().any(|v| holds(v, rest, key)),
        [p, rest @ ..] => t.get(*p).is_some_and(|v| holds(v, rest, key)),
    }
}
