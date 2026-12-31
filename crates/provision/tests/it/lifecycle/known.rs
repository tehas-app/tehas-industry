//! The upper end of the releases industry moves a factory to: the tehas it
//! carries. A factory that runs a newer one keeps every command but the move.

use super::ways::{Does, State, factory, merge, run, set_tag};
use super::*;

/// The tehas the industry of these laws carries, and one after it.
const CARRIED: &str = "v2.3.0-beta.4";
const NEWER: &str = "v2.3.0-beta.5";

/// The refusal of a move of `a` to `tag`, whole.
fn refusal(tag: &str) -> String {
    format!(
        "a: tehas {tag} is newer than {CARRIED}, the newest release this industry knows; nothing \
         was changed. Industry first, then its factories: run sudo industry upgrade, to a release \
         that knows {tag}, then the same command again"
    )
}

/// The refusal where the factory runs an older release than the carried one.
fn with_a_way(tag: &str) -> String {
    format!(
        "{}. To go to {CARRIED} now: sudo industry factory upgrade a --tag {CARRIED}",
        refusal(tag)
    )
}

/// The refusal where the factory runs `runs`, the carried release or past it.
fn at_its_own(tag: &str, runs: &str) -> String {
    format!(
        "{}. It runs {runs}: where the install of that did not finish, sudo industry factory \
         upgrade a --tag {runs} finishes it",
        refusal(tag)
    )
}

/// The refusal where the machine does not run.
fn start_first(tag: &str) -> String {
    format!(
        "{}. Its machine does not run, so it does not say which release it has: if that is {tag} \
         already, run sudo industry factory start a first, then this command again",
        refusal(tag)
    )
}

/// The industry of `f` carries `kit`.
fn carries(f: &Fake, kit: &str) {
    f.kit.set(kit.to_owned()).unwrap();
}

/// No call of `f` changes a thing: the factory was asked questions at most.
fn only_asked(f: &Fake) {
    for c in f.calls() {
        let reads = [
            "tehas@a api --json",
            "tehas@a status --json",
            "port state a",
            "port note a Drain",
        ];
        assert!(reads.contains(&c.as_str()), "{c}");
    }
}

#[test]
fn industry_knows_the_tehas_it_carries() {
    let pin = include_str!("../../../../../vendor/tehas/PIN");
    assert_eq!(provision::create::System.kit_tag(), pin);
}

/// A patch, a later stage and the final of the carried prerelease are newer.
#[tokio::test]
async fn an_upgrade_to_a_newer_tag_is_refused_after_reads_alone() {
    for tag in [
        NEWER,
        "v2.3.0-rc.1",
        "v2.3.0",
        "v2.3.1",
        "v2.4.0-alpha.1",
        "v3.0.0",
    ] {
        for no_drain in [false, true] {
            let d = Dirs::release("v2.2.2");
            let before = d.factory();
            let f = upgradable("v2.2.2", tag);
            carries(&f, CARRIED);
            let (r, _) = run_at(&f, &d, no_drain, Some(tag)).await;
            assert_eq!(outcome(r), (78, with_a_way(tag)));
            assert_eq!(d.factory(), before, "{tag}: factory.toml is as it was");
            only_asked(&f);
        }
    }
}

/// The carried final of the laws of a patch, and a patch of its minor.
const FINAL: &str = "v2.3.0";
const PATCH: &str = "v2.3.2";
/// A package whose industry every law here is, and the lists carried.
const FITS: &str = r#"{"api": 1, "industry": "v2.3.0"}"#;
const LISTS: &str = port_site::entry::SHIPPED_LIST;

/// A factory at `runs` with `toml` in its settings, under an industry that
/// carries [`FINAL`], or `runs` where that is of 2.4. The package of `tag` on the code host holds `requires` and
/// `lists`, where they are given.
fn beside_a_final(
    runs: &str,
    toml: &str,
    tag: &str,
    requires: Option<&str>,
    lists: Option<&str>,
) -> (Fake, Dirs, State) {
    let made = factory(false, runs, runs, toml);
    let ahead = runs.starts_with("v2.4");
    carries(&made.0, if ahead { runs } else { FINAL });
    let labels = provision::releases::pinned_labels().as_bytes();
    let mut members = members();
    members.push((provision::releases::LABELS_MEMBER, labels));
    members.extend(requires.map(|text| ("api/requires.json", text.as_bytes())));
    members.extend(lists.map(|text| ("api/plugins-default", text.as_bytes())));
    give(
        &made.0,
        tag,
        &provision::layout::signed_tehas_release(tag, &members).0,
    );
    made
}

/// The lists with one question more.
fn one_more_question() -> String {
    let mut list: serde_json::Value = serde_json::from_str(LISTS).unwrap();
    list["entries"][0]["entry"]["operations"]["NewQuestion"] = json!("0");
    list.to_string()
}

/// The lists with `value` for the member at `path`, whose parent is there.
fn lists_with(path: &str, value: serde_json::Value) -> String {
    let mut list: serde_json::Value = serde_json::from_str(LISTS).unwrap();
    let (of, name) = path.rsplit_once('/').unwrap();
    list.pointer_mut(of).unwrap()[name] = value;
    list.to_string()
}

/// Nothing of `f` was drained or pushed, and its settings are `before`.
fn untouched(f: &Fake, d: &Dirs, state: &State, before: &str, case: &str) {
    assert_eq!(d.factory(), before, "{case}");
    assert!(!state.0.lock().unwrap().drained, "{case}");
    assert!(f.port().pushed().is_empty(), "{case}");
    assert!(f.calls().iter().all(|c| !c.contains(" drain")), "{case}");
}

#[tokio::test(start_paused = true)]
async fn a_patch_of_the_carried_final_is_taken() {
    for (does, toml) in [
        (Does::Upgrade(PATCH.to_owned()), FINAL),
        (Does::Plain, PATCH),
    ] {
        let (f, mut d, state) = beside_a_final(FINAL, toml, PATCH, Some(FITS), Some(LISTS));
        let (code, said) = run(&f, &mut d, &does).await;
        assert_eq!(code, 0, "{does:?}: {said}");
        finished(&f, &state, PATCH);
        assert!(d.factory().contains(PATCH));
    }
    let (f, mut d, state) = beside_a_final(FINAL, PATCH, PATCH, Some(FITS), Some(LISTS));
    state.0.lock().unwrap().drained = true;
    let (code, said) = run(&f, &mut d, &Does::Create).await;
    assert_eq!(code, 0, "{said}");
    // It is installed from the files that were looked at.
    assert_eq!(said.matches("download tehas").count(), 1, "{said}");
    assert_eq!(state.0.lock().unwrap().programs, PATCH);
}

/// A patch that needs a later industry, or whose lists this one does not know, stops an
/// upgrade and a create with 78, before a drain and before the machine.
#[tokio::test(start_paused = true)]
async fn a_patch_that_needs_a_later_industry_changes_nothing() {
    let more = one_more_question();
    let member = lists_with("/entries/0/entry/new_rule", json!([]));
    let form = lists_with("/api", json!(2));
    let later = r#"{"api": 1, "industry": "v9.8.8"}"#;
    for (requires, lists, says) in [
        (Some(FITS), Some(more.as_str()), "(github: operations)"),
        (
            Some(FITS),
            Some(member.as_str()),
            "the member new_rule of github, which this industry does not know",
        ),
        (
            Some(FITS),
            Some(form.as_str()),
            "it has the form 2, and this industry reads 1",
        ),
        (
            Some(later),
            Some(LISTS),
            "needs industry v9.8.8 or a later one, and this is v9.8.7",
        ),
        (None, Some(LISTS), "it has no api/requires.json"),
        (Some("{"), Some(LISTS), "api/requires.json does not read"),
        (Some(FITS), None, "its package has none"),
    ] {
        for (does, toml) in [
            (Does::Upgrade(PATCH.to_owned()), FINAL),
            (Does::Plain, PATCH),
            (Does::Create, PATCH),
        ] {
            let case = format!("{does:?}, {says}");
            let (f, mut d, state) = beside_a_final("v2.2.2", toml, PATCH, requires, lists);
            let before = d.factory();
            let (code, said) = run(&f, &mut d, &does).await;
            assert_eq!(code, 78, "{case}: {said}");
            let why = last(&said);
            assert!(why.contains(says), "{case}: {why}");
            assert!(
                why.contains("nothing was changed. Industry first"),
                "{case}: {why}"
            );
            let way =
                format!("To go to {FINAL} now: sudo industry factory upgrade a --tag {FINAL}");
            assert!(why.ends_with(&way), "{case}: {why}");
            untouched(&f, &d, &state, &before, &case);
        }
    }
}

/// A factory that runs such a patch already is not moved: its repair goes on.
#[tokio::test(start_paused = true)]
async fn a_factory_that_runs_the_patch_already_is_repaired() {
    let more = one_more_question();
    let (f, mut d, state) = beside_a_final(PATCH, PATCH, PATCH, Some(FITS), Some(&more));
    unfinished(&f, &state, PATCH, true);
    let (code, said) = run(&f, &mut d, &Does::Upgrade(PATCH.to_owned())).await;
    assert_eq!(code, 0, "{said}");
    finished(&f, &state, PATCH);
}

/// Without a package to look at, a patch is a release that industry does not
/// know: from a checkout, and without a drain.
#[tokio::test]
async fn a_patch_without_a_package_is_refused() {
    for (d, no_drain) in [(Dirs::new(FINAL), false), (Dirs::release(FINAL), true)] {
        let f = upgradable(FINAL, PATCH);
        carries(&f, FINAL);
        let (code, why) = outcome(run_at(&f, &d, no_drain, Some(PATCH)).await.0);
        assert_eq!(code, 78, "{why}");
        assert!(why.contains("v2.3.2 is newer than v2.3.0, "), "{why}");
    }
}

/// The newest release is of a later minor: the refusal says how a patch of the
/// carried one is taken. An industry that carries a prerelease takes none.
#[tokio::test(start_paused = true)]
async fn a_plain_upgrade_past_the_minor_names_the_tag_of_a_patch() {
    for (kit, newest, names) in [
        (FINAL, "v2.4.0", true),
        (FINAL, "v3.0.0", true),
        (CARRIED, "v2.4.0", false),
        (CARRIED, NEWER, false),
    ] {
        let (f, mut d, state) = factory(false, "v2.2.2", newest, "v2.2.2");
        carries(&f, kit);
        newest.clone_into(&mut state.0.lock().unwrap().newest);
        let (code, said) = run(&f, &mut d, &Does::Plain).await;
        assert_eq!(code, 78, "{said}");
        let way = "sudo industry factory upgrade a --tag v2.3.N, with its number";
        assert_eq!(said.contains(way), names, "{kit}, {newest}: {said}");
    }
}

/// An older release whose plugin asks what the gateway does not list is
/// refused too, as its patch may be of a later day than this industry.
#[tokio::test(start_paused = true)]
async fn an_older_release_with_a_question_of_its_own_is_refused() {
    let more = one_more_question();
    let older = "v2.2.9";
    for (lists, taken) in [
        (None, true),
        (Some(LISTS), true),
        (Some(more.as_str()), false),
    ] {
        let (f, mut d, state) = beside_a_final("v2.2.2", "v2.2.2", older, None, lists);
        let before = d.factory();
        let (code, said) = run(&f, &mut d, &Does::Upgrade(older.to_owned())).await;
        if taken {
            assert_eq!(code, 0, "{said}");
            continue;
        }
        assert_eq!(code, 78, "{said}");
        assert!(last(&said).contains("NewQuestion among them"), "{said}");
        untouched(&f, &d, &state, &before, older);
    }
}

#[tokio::test]
async fn a_plain_upgrade_to_a_newer_newest_release_is_refused_and_the_factory_goes_on() {
    for (runs, says) in [
        ("v2.2.2", with_a_way(NEWER)),
        (CARRIED, at_its_own(NEWER, CARRIED)),
    ] {
        let d = Dirs::release(runs);
        let before = d.factory();
        let f = upgradable(runs, NEWER);
        carries(&f, CARRIED);
        f.answer(
            "tehas@a status --json",
            &[versions(runs, NEWER, Some(true))],
        );
        let (r, _) = run_at(&f, &d, false, None).await;
        assert_eq!(outcome(r), (78, says));
        assert_eq!(d.factory(), before, "factory.toml is as it was");
        only_asked(&f);
    }
}

#[tokio::test]
async fn a_plain_upgrade_to_a_newer_tag_of_factory_toml_is_refused() {
    for (runs, says) in [
        ("v2.2.2", with_a_way(NEWER)),
        (CARRIED, at_its_own(NEWER, CARRIED)),
    ] {
        let d = Dirs::release(NEWER);
        let before = d.factory();
        let f = upgradable(runs, NEWER);
        carries(&f, CARRIED);
        let (r, _) = run_at(&f, &d, false, None).await;
        assert_eq!(outcome(r), (78, says));
        assert_eq!(d.factory(), before);
        only_asked(&f);
    }
}

#[tokio::test]
async fn an_upgrade_up_to_the_carried_release_goes_on() {
    for (runs, tag) in [
        ("v2.2.2", CARRIED),
        ("v2.2.2", "v2.3.0-beta.2"),
        ("v2.2.2", "v2.3.0-alpha.9"),
        (CARRIED, "v2.3.0-beta.2"),
        // The way back from a release industry does not know.
        (NEWER, CARRIED),
        (factory_api::LOWEST, "v2.0.0-rc.2"),
    ] {
        let d = Dirs::release(runs);
        let f = upgradable(runs, tag);
        carries(&f, CARRIED);
        let (code, why) = outcome(run_tag(&f, &d, tag).await.0);
        assert_eq!(code, 0, "{runs} to {tag}: {why}");
        assert_eq!(d.factory(), factory_toml(tag));
        assert!(f.calls().iter().any(|c| c.contains(&update_cmd(tag))));
    }
}

#[tokio::test]
async fn a_carried_commit_or_branch_sets_no_upper_end() {
    for kit in ["commit 0123456789abcdef0123456789abcdef01234567", "main"] {
        let d = Dirs::release("v2.2.2");
        let f = upgradable("v2.2.2", "v9.9.9");
        carries(&f, kit);
        let (code, why) = outcome(run_tag(&f, &d, "v9.9.9").await.0);
        assert_eq!(code, 0, "{kit}: {why}");
    }
}

#[tokio::test]
async fn a_factory_on_a_branch_is_upgraded_whatever_industry_carries() {
    let d = Dirs::new("main");
    let f = upgradable("main", "main");
    carries(&f, CARRIED);
    run_at(&f, &d, false, None).await.0.unwrap();
}

/// A factory at `runs` with `tag` in its settings, under an industry that
/// carries [`CARRIED`].
fn set_to(runs: &str, tag: &str) -> (Fake, Dirs, State) {
    let made = factory(false, runs, tag, tag);
    carries(&made.0, CARRIED);
    made
}

/// The last line of what a refused command said.
fn last(said: &str) -> &str {
    said.lines().last().unwrap_or_default()
}

/// The install of `tag` on `a` was begun by an upgrade that failed, and its
/// drain and mark stand where it is `drained`.
fn unfinished(f: &Fake, state: &State, tag: &str, drained: bool) {
    let begun = provision::Install::Begun(tag.to_owned());
    provision::install_write(f, "a", &begun).unwrap();
    state.0.lock().unwrap().drained = drained;
    if drained {
        f.drain_note("upgrade");
    }
}

/// The install at the carried release is not finished, by an upgrade that
/// failed or for a new key, and a newer release is out: the refusal names the
/// command that finishes it, and that command does.
#[tokio::test(start_paused = true)]
async fn a_refused_plain_upgrade_names_what_finishes_the_install_of_the_carried_release() {
    for drained in [true, false] {
        let (f, mut d, state) = factory(false, CARRIED, NEWER, CARRIED);
        carries(&f, CARRIED);
        NEWER.clone_into(&mut state.0.lock().unwrap().newest);
        unfinished(&f, &state, CARRIED, drained);
        let before = d.factory();
        let (r, _) = run_at(&f, &d, false, None).await;
        let still = format!(
            "\na is still drained by an upgrade that failed: if the factory is right as it is, \
             `sudo industry factory undrain a --repo {}` takes the drain back",
            d.repo.display()
        );
        let still = if drained { still } else { String::new() };
        let says = at_its_own(NEWER, CARRIED) + &still;
        assert_eq!(outcome(r), (78, says), "drained {drained}");
        assert_eq!(d.factory(), before);
        assert_eq!(state.0.lock().unwrap().drained, drained);

        let (code, said) = run(&f, &mut d, &Does::Upgrade(CARRIED.to_owned())).await;
        assert_eq!(code, 0, "drained {drained}: {said}");
        finished(&f, &state, CARRIED);
    }
}

/// The install of `tag` is on record as done, and no drain stands.
pub(super) fn finished(f: &Fake, state: &State, tag: &str) {
    let done = provision::Install::Done(tag.to_owned());
    assert_eq!(provision::install_read(f, "a"), Ok(Some(done)));
    let now = state.0.lock().unwrap();
    assert_eq!((now.programs.as_str(), now.drained), (tag, false));
}

/// A factory that runs the newer release already is not moved by an upgrade to
/// it, which finishes its install.
#[tokio::test(start_paused = true)]
async fn an_upgrade_of_a_factory_that_runs_the_newer_tag_finishes_its_install() {
    for toml in [NEWER, CARRIED] {
        for does in [Does::Upgrade(NEWER.to_owned()), Does::Plain] {
            if toml == CARRIED && does == Does::Plain {
                continue;
            }
            for drained in [true, false] {
                let (f, mut d, state) = set_to(NEWER, NEWER);
                set_tag(&mut d, toml);
                merge(&f, &d);
                unfinished(&f, &state, NEWER, drained);
                let (code, said) = run(&f, &mut d, &does).await;
                assert_eq!(code, 0, "{does:?}, drained {drained}: {said}");
                finished(&f, &state, NEWER);
            }
        }
    }
}

/// Such a factory is moved to no release that is newer still.
#[tokio::test(start_paused = true)]
async fn a_factory_ahead_of_industry_is_moved_no_further() {
    let (f, d, state) = set_to(NEWER, NEWER);
    "v2.3.0-rc.1".clone_into(&mut state.0.lock().unwrap().newest);
    let (r, _) = run_at(&f, &d, false, None).await;
    assert_eq!(outcome(r), (78, at_its_own("v2.3.0-rc.1", NEWER)));
}

/// An upgrade of a stopped machine ends as it does where industry carries the
/// tag, if the record has it as done, and is refused if not. Neither starts it.
#[tokio::test]
async fn an_upgrade_of_a_stopped_machine_starts_nothing() {
    let mut ends = Vec::new();
    for (kit, record) in [("v99.0.0", NEWER), (CARRIED, NEWER), (CARRIED, CARRIED)] {
        let d = Dirs::release(NEWER);
        let f = upgradable(NEWER, NEWER);
        carries(&f, kit);
        f.fails.lock().unwrap().push("tehas@a ".to_owned());
        let done = provision::Install::Done(record.to_owned());
        provision::install_write(&f, "a", &done).unwrap();
        f.at(Presence::Stopped);
        ends.push(outcome(run_tag(&f, &d, NEWER).await.0));
        assert_eq!(f.port().presence(&a()), Presence::Stopped);
    }
    assert_eq!(ends[0].0, 1, "{ends:?}");
    assert!(ends[0].1.contains("asks the factory's own program"));
    assert_eq!(ends[1], ends[0]);
    assert_eq!(ends[2], (78, start_first(NEWER)));
}

#[tokio::test(start_paused = true)]
async fn a_create_at_a_newer_tag_than_the_factory_runs_is_refused() {
    let none = || None;
    let done = |tag: &str| Some(provision::Install::Done(tag.to_owned()));
    let begun = Some(provision::Install::Begun(NEWER.to_owned()));
    let (gone, up, down) = (Presence::Missing, Presence::Running, Presence::Stopped);
    let older = "v2.2.2";
    for (at, link, silent, record, says) in [
        (gone, NEWER, false, none(), refusal(NEWER)),
        // A release put in place by a create that was cut before the setup:
        // the factory still runs the other one, and says so.
        (up, NEWER, false, none(), with_a_way(NEWER)),
        // What the factory says comes before a record of another day.
        (up, older, false, done(NEWER), with_a_way(NEWER)),
        (up, older, true, none(), with_a_way(NEWER)),
        (down, NEWER, false, none(), start_first(NEWER)),
        (down, NEWER, false, done(older), start_first(NEWER)),
        (down, NEWER, false, begun, start_first(NEWER)),
    ] {
        let case = format!("{at:?}, link {link}, silent {silent}, {record:?}");
        let (f, mut d, state) = set_to(older, NEWER);
        {
            let mut now = state.0.lock().unwrap();
            link.clone_into(&mut now.link);
            now.silent = silent;
        }
        if let Some(record) = &record {
            provision::install_write(&f, "a", record).unwrap();
        }
        f.at(at);
        let before = d.factory();
        let notes = f.calls().iter().filter(|c| c.contains("set note")).count();
        let (code, said) = run(&f, &mut d, &Does::Create).await;
        assert_eq!((code, last(&said)), (78, says.as_str()), "{case}");
        assert_eq!(f.port().presence(&a()), at, "the machine is let be");
        assert!(f.port().pushed().is_empty(), "{case}");
        let after = f.calls().iter().filter(|c| c.contains("set note")).count();
        assert_eq!(after, notes, "{case}: {:#?}", f.calls());
        assert_eq!(d.factory(), before);
    }
}

/// A machine that does not answer proves nothing, and the refusal says why.
#[tokio::test(start_paused = true)]
async fn a_create_where_the_release_in_use_does_not_read_is_refused() {
    let (f, mut d, state) = set_to(NEWER, NEWER);
    {
        let mut now = state.0.lock().unwrap();
        (now.silent, now.unread) = (true, true);
    }
    let (code, said) = run(&f, &mut d, &Does::Create).await;
    let says = format!(
        "{}. Which release it runs could not be read: ",
        refusal(NEWER)
    );
    assert_eq!(code, 78, "{said}");
    assert!(last(&said).starts_with(&says), "{said}");
}

/// The create is the repair of a factory, whoever moved it: one that runs the
/// tag of its settings is created again, also when it is silent, and when it is
/// stopped and its record says that its install was done.
#[tokio::test(start_paused = true)]
async fn a_create_of_a_factory_that_runs_the_newer_tag_goes_on() {
    for (silent, stopped) in [(false, false), (true, false), (false, true)] {
        let (f, mut d, state) = set_to(NEWER, NEWER);
        {
            let mut now = state.0.lock().unwrap();
            (now.silent, now.drained) = (silent, true);
        }
        if stopped {
            let done = provision::Install::Done(NEWER.to_owned());
            provision::install_write(&f, "a", &done).unwrap();
            f.at(Presence::Stopped);
        }
        let (code, said) = run(&f, &mut d, &Does::Create).await;
        assert_eq!(code, 0, "silent {silent}, stopped {stopped}: {said}");
        assert_eq!(state.0.lock().unwrap().programs, NEWER);
    }
}

#[tokio::test(start_paused = true)]
async fn a_factory_that_runs_a_newer_tag_is_drained_undrained_stopped_and_started() {
    let (f, mut d, _) = set_to(NEWER, NEWER);
    for does in [Does::Drain, Does::Undrain] {
        let (code, said) = run(&f, &mut d, &does).await;
        assert_eq!(code, 0, "{does:?}: {said}");
    }
    // Drained again: from here the answers are the ones given.
    *f.state.lock().unwrap() = None;
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain --wait", &[drain_answer(&[])]);
    let stopped = stop(&f, &f, "a", asked(None), &mut quiet()).await;
    assert_eq!(stopped, Ok(()));
    assert_eq!(f.port().presence(&a()), Presence::Stopped);
    let (code, said) = run(&f, &mut d, &Does::Start).await;
    assert_eq!(code, 0, "{said}");
}

/// A new factory is not made at such a release either: nothing is on its way
/// back there. Its machine is not begun.
#[tokio::test(start_paused = true)]
async fn a_new_factory_at_an_older_release_with_a_question_of_its_own_is_refused() {
    let (more, older) = (one_more_question(), "v2.2.9");
    let (f, mut d, state) = beside_a_final("v2.2.2", older, older, None, Some(&more));
    f.at(Presence::Missing);
    let before = d.factory();
    let (code, said) = run(&f, &mut d, &Does::Create).await;
    assert_eq!(code, 78, "{said}");
    assert!(last(&said).contains("NewQuestion among them"), "{said}");
    assert_eq!(f.port().presence(&a()), Presence::Missing);
    untouched(&f, &d, &state, &before, older);
}

/// The way back of a factory at the carried release to the last patch of the
/// minor before goes on, whatever that one's plugin asks: v2.3.2 holds the
/// carried lists, and of one that asks more, or whose list does not read, it is
/// said.
#[tokio::test(start_paused = true)]
async fn a_way_back_is_not_cut_off() {
    let more = one_more_question();
    let kit = "v2.4.0-alpha.5";
    for (to, lists, says) in [
        ("v2.3.2", LISTS, None),
        ("v2.3.9", more.as_str(), Some("NewQuestion among them")),
        ("v2.3.9", "{", Some("it does not read")),
    ] {
        let (f, mut d, state) = beside_a_final(kit, kit, to, None, Some(lists));
        let (code, said) = run(&f, &mut d, &Does::Upgrade(to.to_owned())).await;
        assert_eq!(code, 0, "{to}: {said}");
        finished(&f, &state, to);
        let word = "The way back goes on";
        assert_eq!(said.contains(word), says.is_some(), "{to}: {said}");
        assert!(says.is_none_or(|says| said.contains(says)), "{to}: {said}");
    }
}
