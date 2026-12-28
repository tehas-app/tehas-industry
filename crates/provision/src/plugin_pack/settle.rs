//! What a factory is given of its plugins when the code of some did not
//! reach it: the version that runs stays, if the settings still give it every
//! right it has, and else the plugin goes off. A right taken away counts more
//! than a plugin that stays.

use std::collections::BTreeMap;

use factory_api::RunningPlugin;

/// The settings to push, and what a person is told.
#[derive(Debug)]
pub(crate) struct Settled {
    /// The settings with the entry of each plugin as this factory gets it.
    /// They are for its lines alone.
    pub(crate) settings: settings::Settings,
    /// A line for each plugin that did not get what was wanted, those that
    /// go off first.
    pub(crate) says: Vec<String>,
}

/// `s` for the factory `factory`, which runs `running`, when the plugins of
/// `missed` could not be handed over, each with its reason.
pub(crate) fn settle(
    s: &settings::Settings,
    factory: &str,
    running: &[RunningPlugin],
    missed: &BTreeMap<String, String>,
) -> Settled {
    let mut settings = s.clone();
    let (mut off, mut stay) = (Vec::new(), Vec::new());
    for p in &mut settings.plugins {
        let Some(why) = missed.get(&p.name) else {
            continue;
        };
        if !p.factories.iter().any(|f| f == factory) {
            continue;
        }
        let what = format!("plugin {} on {factory}", p.name);
        // A plugin of the same name from another repository is another one.
        let was = running
            .iter()
            .find(|r| r.name == p.name && r.repo == p.repo);
        let given: Vec<&str> = p.grants.iter().flat_map(|g| g.split(' ')).collect();
        let lost: Vec<&str> = was
            .iter()
            .flat_map(|r| &r.grants)
            .map(String::as_str)
            .filter(|word| !given.iter().any(|g| covers(g, word)))
            .collect();
        match was {
            Some(r) if lost.is_empty() => {
                stay.push(format!(
                    "{what}: {}, which it says it runs, stays in force, and {} was wanted: {why}",
                    r.commit, p.commit
                ));
                p.commit.clone_from(&r.commit);
                p.version = None;
                p.grants = Some(r.grants.join(" "));
                continue;
            }
            Some(r) => off.push(format!(
                "{what}: it goes off, since {} is in force with {}, which the settings no longer give, and {} was wanted: {why}",
                r.commit,
                bounded::quoted(&lost.join(" ")),
                p.commit
            )),
            None => stay.push(format!(
                "{what}: nothing of it is in force, and {} was wanted: {why}",
                p.commit
            )),
        }
        p.factories.retain(|f| f != factory);
    }
    off.append(&mut stay);
    Settled {
        settings,
        says: off,
    }
}

/// Whether the granted word `given` lets a plugin do what `word` does: the
/// same word, or a count of tokens that is no lower.
fn covers(given: &str, word: &str) -> bool {
    let count = |w: &str| w.strip_prefix("model:")?.parse::<u64>().ok();
    match (count(given), count(word)) {
        (Some(given), Some(word)) => given >= word,
        _ => given == word,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A factory of the example.
    pub(crate) const A: &str = "acme-web";
    pub(crate) const REPO: &str = "https://example.org/acme/notes";
    pub(crate) const OLD: &str = "1111111111111111111111111111111111111111";
    pub(crate) const NEW: &str = "2222222222222222222222222222222222222222";

    /// The lines factory a gets, after the plugin notes, wanted at NEW with
    /// `grants`, was missed while `running` ran.
    fn lines(grants: &str, running: &[RunningPlugin]) -> (Vec<(String, String)>, Vec<String>) {
        let s = with(grants);
        let missed = BTreeMap::from([("notes".to_owned(), "no way".to_owned())]);
        let got = settle(&s, A, running, &missed);
        (of(&got.settings), got.says)
    }

    fn of(s: &settings::Settings) -> Vec<(String, String)> {
        s.plugin_lines(&s.factories[A], &s.plugin_state(A)).unwrap()
    }

    pub(crate) fn with(grants: &str) -> settings::Settings {
        let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        let root = testing::TestDir::new("plugin-settle");
        let copy = root.join("settings");
        settings::copy(&example, &copy, false).unwrap();
        testing::give_example_listener_cert(&copy, settings::adapter_cert_set);
        let layout = crate::layout::Layout::system();
        let mut s = crate::layout::load_settings(&layout, &copy)
            .unwrap()
            .settings;
        s.plugins = vec![settings::Plugin {
            name: "notes".to_owned(),
            repo: REPO.to_owned(),
            commit: NEW.to_owned(),
            ceiling: "view menu model:900".to_owned(),
            version: Some("1.2.0".to_owned()),
            grants: Some(grants.to_owned()),
            factories: vec![A.to_owned(), "another".to_owned()],
        }];
        s
    }

    pub(crate) fn runs(repo: &str, grants: &[&str]) -> RunningPlugin {
        RunningPlugin {
            name: "notes".to_owned(),
            repo: repo.to_owned(),
            commit: OLD.to_owned(),
            grants: grants.iter().map(|w| (*w).to_owned()).collect(),
            off: false,
        }
    }

    #[test]
    fn the_version_in_force_keeps_its_own_line_and_its_own_grants() {
        let (lines, says) = lines("view menu model:900", &[runs(REPO, &["view", "model:500"])]);
        assert_eq!(
            lines,
            [
                ("TEHAS_PLUGINS".to_owned(), format!("notes={REPO}@{OLD}")),
                (
                    "TEHAS_PLUGIN_GRANTS_NOTES".to_owned(),
                    format!("{OLD} view model:500")
                ),
            ]
        );
        for word in [OLD, NEW, "no way", "plugin notes on "] {
            assert!(says[0].contains(word), "{says:?}");
        }
    }

    #[test]
    fn a_kept_version_never_has_a_right_the_settings_took_away() {
        for (given, lost) in [
            ("menu", "view"),
            ("view model:499", "model:500"),
            ("", "view"),
        ] {
            let (lines, says) = lines(given, &[runs(REPO, &["view", "model:500"])]);
            assert_eq!(lines, [], "{given}");
            assert!(says[0].contains("goes off"), "{says:?}");
            assert!(says[0].contains(lost), "{says:?}");
        }
    }

    /// The rights are the factory's words, and several could read as a sentence.
    #[test]
    fn the_rights_a_factory_names_stand_in_quotes() {
        let named = ["x.", "Next:", "sudo", "sh", "/mnt/other"];
        let (_, says) = lines("view", &[runs(REPO, &named)]);
        let quoted = "in force with \"x. Next: sudo sh /mnt/other\", which";
        assert!(says[0].contains(quoted), "{says:?}");
    }

    #[test]
    fn with_nothing_in_force_the_plugin_is_left_out_and_named() {
        for running in [&[][..], &[runs("https://example.org/acme/other", &[])][..]] {
            let (lines, says) = lines("view", running);
            assert_eq!(lines, []);
            assert!(says[0].contains("nothing of it is in force"), "{says:?}");
        }
    }

    #[test]
    fn what_goes_off_is_said_before_what_stays() {
        let mut s = with("view");
        let mut other = s.plugins[0].clone();
        other.name = "gone".to_owned();
        s.plugins.push(other);
        let mut gone = runs(REPO, &["menu"]);
        gone.name = "gone".to_owned();
        let missed = ["notes", "gone"].map(|n| (n.to_owned(), "no way".to_owned()));
        let got = settle(&s, A, &[runs(REPO, &["view"]), gone], &missed.into());
        assert!(got.says[0].contains("it goes off"), "{:?}", got.says);
        assert!(got.says[1].contains("stays in force"), "{:?}", got.says);
    }

    #[test]
    fn a_plugin_that_was_not_missed_or_is_off_there_is_as_the_settings_say() {
        let s = with("view");
        let running = [runs(REPO, &["view"])];
        let got = settle(&s, A, &running, &BTreeMap::new());
        assert_eq!(got.settings.plugins, s.plugins);
        let missed = BTreeMap::from([("notes".to_owned(), "no way".to_owned())]);
        let got = settle(&s, "c", &running, &missed);
        assert_eq!(got.settings.plugins, s.plugins);
        assert!(got.says.is_empty());
    }
}
