//! The end of a push for a factory's plugins (#3309, #3315): the settings
//! that name them, the code of those the factory cannot fetch, and the
//! factory's own update, which alone puts a plugin in and takes one off.
//!
//! Until here the factory has the lines [`as_it_runs`] gives: what it runs
//! already, as far as the settings still allow it.

use std::collections::BTreeMap;

use factory_api::{PluginStand, RunningPlugin};

use super::settle::{Settled, settle};

/// Names of settings, each with its value.
pub(crate) type Lines = Vec<(String, String)>;

/// What the end of a push does to one factory.
pub(crate) trait Floor {
    /// The code of `p`, as its pack; None for a plugin the factory fetches
    /// itself. Nothing of the factory is changed by the asking.
    fn code(&mut self, p: &settings::Plugin) -> Result<Option<Vec<u8>>, String>;
    /// Writes the factory's settings with `lines` for its plugins.
    fn write(&mut self, lines: &Lines) -> Result<(), String>;
    /// [`Floor::write`], also once the command is interrupted: no line may
    /// name a commit whose code the factory does not have.
    fn put_back(&mut self, lines: &Lines) -> Result<(), String> {
        self.write(lines)
    }
    /// Hands `pack`, the code of `p`, to the factory.
    fn take(&mut self, p: &settings::Plugin, pack: &[u8]) -> Result<(), String>;
    /// Runs the factory's whole update at the version it has.
    fn update(&mut self) -> Result<(), String>;
    /// How each of the factory's plugins stands now.
    fn stands(&mut self) -> Result<Vec<PluginStand>, String>;
    fn say(&mut self, line: &str);
}

/// The lines that leave factory `f`, which runs `running`, as it is: each
/// plugin at the commit it is in force at, and none that is not. One whose
/// rights the settings took away goes off here already, and one that is
/// switched off stays so until the end of the push.
pub(crate) fn as_it_runs(
    s: &settings::Settings,
    f: &settings::Factory,
    running: &[RunningPlugin],
) -> Result<Lines, String> {
    let there = |p: &settings::Plugin| running.iter().any(|r| at(r, p));
    let later = s
        .plugins
        .iter()
        .filter(|p| !there(p))
        .map(|p| (p.name.clone(), String::new()))
        .collect();
    let now = settle(s, &f.name, running, &later).settings;
    let mut lines = lines(&now, f)?;
    let on = now.plugin_state(&f.name).on;
    let off: Vec<&str> = running
        .iter()
        .filter(|r| r.off && on.contains(&r.name))
        .map(|r| r.name.as_str())
        .collect();
    if !off.is_empty() {
        lines.push((crate::create::PLUGINS_OFF.to_owned(), off.join(" ")));
    }
    Ok(lines)
}

/// The lines a factory that runs `running` is moved to another release with:
/// [`as_it_runs`], and every plugin switched off. It keeps its code, and the
/// exit of the move then speaks of the factory alone: a plugin the new
/// release refuses stops nothing. [`finish`] switches them on.
pub(crate) fn as_it_moves(
    s: &settings::Settings,
    f: &settings::Factory,
    mut running: Vec<RunningPlugin>,
) -> Result<Lines, String> {
    running.iter_mut().for_each(|r| r.off = true);
    as_it_runs(s, f, &running)
}

/// Whether `r` is `p` at the commit of its entry.
fn at(r: &RunningPlugin, p: &settings::Plugin) -> bool {
    (&r.name, &r.repo, &r.commit) == (&p.name, &p.repo, &p.commit)
}

fn lines(s: &settings::Settings, f: &settings::Factory) -> Result<Lines, String> {
    s.plugin_lines(f, &s.plugin_state(&f.name))
}

/// Gives factory `f`, which ran `running` before the push, the plugins the
/// settings `s` name for it. Err names each plugin that did not get what was
/// wanted; the factory then runs what [`settle`] left it.
///
/// `updated`: the factory's own update has run since the push wrote what
/// [`as_it_runs`] gives, so that one with no plugin has none left. Else the
/// update runs whatever `running` says: a run that was cut may have taken a
/// plugin's line away and not the plugin.
pub(crate) fn finish(
    floor: &mut impl Floor,
    s: &settings::Settings,
    f: &settings::Factory,
    running: &[RunningPlugin],
    updated: bool,
) -> Result<(), String> {
    let on = |p: &&settings::Plugin| p.factories.contains(&f.name);
    if updated && !s.plugins.iter().any(|p| on(&p)) {
        return Ok(());
    }
    let mut missed = BTreeMap::new();
    let mut packs = Vec::new();
    for p in s.plugins.iter().filter(on) {
        // A factory keeps the code of what it runs.
        if running.iter().any(|r| at(r, p)) {
            continue;
        }
        match floor.code(p) {
            Ok(Some(pack)) => packs.push((p, pack)),
            Ok(None) => {}
            Err(why) => {
                missed.insert(p.name.clone(), why);
            }
        }
    }
    let mut now = settle(s, &f.name, running, &missed);
    if let Err(why) = floor.write(&lines(&now.settings, f)?) {
        // It may have reached the machine all the same.
        let before = match updated {
            true => as_it_moves(s, f, running.to_vec())?,
            false => as_it_runs(s, f, running)?,
        };
        return Err(match floor.put_back(&before) {
            Ok(()) => why,
            Err(e) => format!("{why}; {e}"),
        });
    }
    // `take` reads which commit is wanted from the settings just written.
    let before = missed.len();
    for (p, pack) in packs {
        if let Err(why) = floor.take(p, &pack) {
            missed.insert(p.name.clone(), why);
        }
    }
    if missed.len() > before {
        // The update ends badly for a plugin whose code it cannot get, and
        // clears away the code of a commit that no line names, so the lines
        // are put right before it runs.
        now = settle(s, &f.name, running, &missed);
        floor.put_back(&lines(&now.settings, f)?)?;
    }
    let Settled { says, .. } = &now;
    says.iter().for_each(|line| floor.say(line));
    let mut wrong = says.clone();
    let updated = floor.update();
    // An update that ends badly names no plugin, and one that ends well may
    // have left one off.
    let on: Vec<&settings::Plugin> = now.settings.plugins.iter().filter(on).collect();
    match floor.stands() {
        Ok(stands) => wrong.extend(on.iter().filter_map(|p| {
            let why = match stands.iter().find(|s| s.name == p.name) {
                Some(PluginStand { why: None, .. }) => return None,
                Some(PluginStand { why: Some(why), .. }) => {
                    &format!("the factory said {}", bounded::quoted(&super::heard(why)))
                }
                None => "it does not list it",
            };
            Some(format!(
                "plugin {} on {}: not in force: {why}",
                p.name, f.name
            ))
        })),
        Err(why) if !on.is_empty() => wrong.push(why),
        Err(_) => {}
    }
    wrong.extend(
        updated
            .err()
            .map(|e| format!("the factory's own update ended badly: {e}")),
    );
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::settle::tests::{A, NEW, OLD, REPO, runs, with};
    use super::*;

    /// A factory that notes what is done to it, in order.
    #[derive(Default)]
    struct Noted {
        did: Vec<String>,
        /// What the asking for the code comes to; None: the factory fetches.
        code: Option<Result<Vec<u8>, String>>,
        refuses: bool,
        update: Option<String>,
        /// Why the factory says that the plugin is not ready.
        off: Option<&'static str>,
    }

    impl Floor for Noted {
        fn code(&mut self, p: &settings::Plugin) -> Result<Option<Vec<u8>>, String> {
            self.did.push(format!("code {}", p.commit));
            self.code.clone().transpose()
        }
        fn write(&mut self, lines: &Lines) -> Result<(), String> {
            let all: Vec<&str> = lines.iter().map(|(_, v)| v.as_str()).collect();
            self.did.push(format!("write {}", all.join("; ")));
            Ok(())
        }
        fn take(&mut self, p: &settings::Plugin, pack: &[u8]) -> Result<(), String> {
            self.did.push(format!("take {} {}", p.commit, pack.len()));
            match self.refuses {
                true => Err("a refusal".to_owned()),
                false => Ok(()),
            }
        }
        fn update(&mut self) -> Result<(), String> {
            self.did.push("update".to_owned());
            self.update.clone().map_or(Ok(()), Err)
        }
        fn stands(&mut self) -> Result<Vec<PluginStand>, String> {
            Ok(vec![PluginStand {
                name: "notes".to_owned(),
                why: self.off.map(str::to_owned),
            }])
        }
        fn say(&mut self, _: &str) {
            self.did.push("say".to_owned());
        }
    }

    fn pushed(
        mut floor: Noted,
        grants: &str,
        running: &[RunningPlugin],
    ) -> (Result<(), String>, Vec<String>) {
        let s = with(grants);
        let f = &s.factories[A];
        let got = finish(&mut floor, &s, f, running, false);
        (got, floor.did)
    }

    /// A factory moves with its plugins off, and the end switches them on,
    /// though nothing else about them is new.
    #[test]
    fn a_plugin_that_was_off_for_a_move_is_switched_on_at_the_end() {
        let s = with("view");
        let f = &s.factories[A];
        let ran = vec![RunningPlugin {
            commit: NEW.to_owned(),
            ..runs(REPO, &["view"])
        }];
        let moved = as_it_moves(&s, f, ran.clone()).unwrap();
        let off = ("TEHAS_PLUGINS_OFF".to_owned(), "notes".to_owned());
        assert_eq!(moved.last(), Some(&off), "{moved:?}");
        let mut waits = ran;
        waits[0].off = true;
        assert_eq!(as_it_runs(&s, f, &waits).unwrap(), moved);
        let (got, did) = pushed(Noted::default(), "view", &waits);
        assert_eq!((got, did), (Ok(()), vec![line(NEW), "update".to_owned()]));
    }

    #[test]
    fn a_plugin_the_factory_refuses_is_named_with_its_reason() {
        let floor = Noted {
            off: Some("it requires tehas 2.9"),
            ..private()
        };
        let why = pushed(floor, "view", &[]).0.unwrap_err();
        assert!(why.contains("plugin notes on acme-web"), "{why}");
        assert!(why.contains("it requires tehas 2.9"), "{why}");
    }

    fn private() -> Noted {
        Noted {
            code: Some(Ok(vec![1, 2, 3])),
            ..Noted::default()
        }
    }

    fn line(commit: &str) -> String {
        format!("write notes={REPO}@{commit}; {commit} view")
    }

    #[test]
    fn a_private_plugin_is_named_then_handed_over_then_put_in() {
        let (got, did) = pushed(private(), "view", &[]);
        assert_eq!(got, Ok(()));
        let want = [format!("code {NEW}"), line(NEW), format!("take {NEW} 3")];
        assert_eq!(did[..3], want);
        assert_eq!(did[3..], ["update"]);
    }

    #[test]
    fn a_plugin_the_factory_fetches_is_named_and_put_in() {
        let (got, did) = pushed(Noted::default(), "view", &[]);
        assert_eq!(got, Ok(()));
        assert_eq!(did, [format!("code {NEW}"), line(NEW), "update".to_owned()]);
    }

    #[test]
    fn a_new_plugin_that_is_not_taken_is_out_again_before_the_update() {
        let floor = Noted {
            refuses: true,
            ..private()
        };
        let (got, did) = pushed(floor, "view", &[]);
        assert!(got.unwrap_err().contains("a refusal"));
        assert_eq!(
            did[2..],
            [&format!("take {NEW} 3"), "write ", "say", "update"]
        );
    }

    #[test]
    fn the_version_in_force_is_back_before_the_update() {
        let running = [runs(REPO, &["view"])];
        let floor = Noted {
            refuses: true,
            ..private()
        };
        let (got, did) = pushed(floor, "view", &running);
        assert!(got.unwrap_err().contains("stays in force"));
        assert_eq!(did[1], line(NEW));
        assert_eq!(did[3..], [&line(OLD), "say", "update"]);
    }

    #[test]
    fn code_that_industry_cannot_read_changes_no_line_of_a_plugin_in_force() {
        let running = [runs(REPO, &["view"])];
        let floor = Noted {
            code: Some(Err("no way".to_owned())),
            ..Noted::default()
        };
        let (got, did) = pushed(floor, "view", &running);
        assert!(got.unwrap_err().contains("no way"));
        assert_eq!(did[1..], [&line(OLD), "say", "update"]);
    }

    /// Nothing is fetched or handed over, and the update sees to it that the
    /// factory runs no other.
    #[test]
    fn what_a_factory_runs_is_not_fetched_again() {
        let mut same = runs(REPO, &["view"]);
        same.commit = NEW.to_owned();
        let (got, did) = pushed(private(), "view", &[same]);
        assert_eq!((got, did), (Ok(()), vec![line(NEW), "update".to_owned()]));
    }

    /// A run that was cut took the line of a plugin that was turned off, and
    /// the factory lists it no more: only its update takes the plugin away.
    /// Where one has run since, there is nothing left to do.
    #[test]
    fn a_factory_with_no_plugin_is_updated_unless_it_just_was() {
        let mut s = with("view");
        s.plugins[0].factories.clear();
        for (updated, want) in [(false, vec!["write ", "update"]), (true, vec![])] {
            let mut floor = private();
            finish(&mut floor, &s, &s.factories[A], &[], updated).unwrap();
            assert_eq!(floor.did, want);
        }
    }

    /// The code is there already, and only the rights are other ones.
    #[test]
    fn a_change_of_rights_alone_is_put_in_by_an_update() {
        let mut same = runs(REPO, &["view", "menu"]);
        same.commit = NEW.to_owned();
        let (got, did) = pushed(private(), "view", &[same]);
        assert_eq!((got, did), (Ok(()), vec![line(NEW), "update".to_owned()]));
    }

    /// #3315: what is turned off is gone only after the factory's update.
    #[test]
    fn a_plugin_that_was_turned_off_is_taken_away_by_an_update() {
        let mut s = with("view");
        s.plugins[0].factories.clear();
        let running = [runs(REPO, &["view"])];
        let f = &s.factories[A];
        assert_eq!(as_it_runs(&s, f, &running).unwrap(), []);
        let mut floor = private();
        finish(&mut floor, &s, f, &running, false).unwrap();
        assert_eq!(floor.did, ["write ", "update"]);
    }

    #[test]
    fn until_the_end_a_factory_has_what_it_runs_and_no_right_that_was_taken() {
        let of = |grants: &str, running: &[RunningPlugin]| {
            let s = with(grants);
            let lines = as_it_runs(&s, &s.factories[A], running).unwrap();
            lines.into_iter().map(|(_, v)| v).collect::<Vec<_>>()
        };
        let running = [runs(REPO, &["view"])];
        assert_eq!(of("view menu", &running)[0], format!("notes={REPO}@{OLD}"));
        assert_eq!(of("menu", &running), [""; 0]);
        assert_eq!(of("view", &[]), [""; 0]);
    }

    #[test]
    fn an_update_that_fails_fails_the_push() {
        let floor = Noted {
            update: Some("exit 1".to_owned()),
            ..private()
        };
        assert_eq!(
            pushed(floor, "view", &[]).0,
            Err("the factory's own update ended badly: exit 1".to_owned())
        );
        // And hides nothing of what came before it.
        let floor = Noted {
            update: Some("exit 1".to_owned()),
            refuses: true,
            ..private()
        };
        let why = pushed(floor, "view", &[]).0.unwrap_err();
        assert!(why.contains("a refusal") && why.contains("exit 1"), "{why}");
    }
}
