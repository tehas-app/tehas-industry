//! [`recipe`]: the container recipe an annex is applied by is the registry
//! entry it holds, every name, path and word of it: the recipe reads every
//! word from the entry, and only its kind guard and the plant's arms name
//! the service. A second annex of the same dress needs its entry, its
//! plant's settings arm and its service name on the host's port, and is
//! read by the same recipe besides. An entry the host's port names no
//! container for is refused, and so is one named after a container of the
//! port that is no annex: the port's set of containers is its own, the
//! registry owns the annex names, and a name either cannot answer for is a
//! fault, not a guess (#2527 A2).

use settings::view::annex::{OBEYA, Plant, Spec};

use super::recipe;

/// The other entry these tests read: everything the recipe takes from the
/// entry is Yokoten's. Its name is Obeya's, the name of the one annex the
/// host's port names a container for today: an entry resolves only to an
/// annex service, so a second annex's entry would carry its own name once
/// the port names its container too; the plant the entry points at is none
/// of the recipe's business here, so it stays the only plant there is.
fn yokoten() -> Spec {
    Spec {
        name: settings::view::annex::NAME,
        repo: "yokoten-org/tehas-annex-yokoten",
        program: "tehas-yokoten",
        plant: Plant::Obeya,
        guide: "Yokoten",
        release_words: "a Yokoten release",
        key_words: "Yokoten's key",
        key_env: "INDUSTRY_ANNEX_YOKOTEN_KEY",
        user: "yokoten",
        state: "/var/lib/tehas-yokoten",
        state_mode: "0700",
        settings_dir: "/etc/tehas-yokoten",
        config: "/etc/tehas-yokoten/config.json",
        secrets: "/etc/tehas-yokoten/secrets",
        key_file: "/etc/tehas-yokoten/key.env",
        unit: "tehas-yokoten.service",
        drop_ins: "/etc/systemd/system/tehas-yokoten.service.d",
        status_sh: "cat /proc/$(systemctl show -p MainPID --value tehas-yokoten.service)/status",
        install_words: "install the trusted roots",
        user_words: "make Yokoten's user",
        enable_words: "start Yokoten at boot",
        restart_words: "start Yokoten with what was written",
        answer_words: "see Yokoten answer",
        turn_off_words: "turn Yokoten off",
        container_words: "Yokoten's container",
        no_sandbox_words: "Yokoten did not run under its sandbox",
        applied_words: "Yokoten's files and program: already applied",
        served_route: "/annex/yokoten/serves",
        workshop_calls_words: "Yokoten's calls would not reach it",
        workshop_needed_words: "Yokoten",
    }
}

/// The recipe of an entry that is not Obeya's is that entry: its names, its
/// paths, its words and its route, and not one of Obeya's. The one recipe
/// reads the entry whole; a second annex needs its entry, its plant's
/// settings arm and its service name on the host's port, and its data is
/// read as this entry's is.
#[test]
fn a_second_registry_entry_is_the_recipe_with_its_own_data() {
    let y = yokoten();
    let r = recipe(&y).unwrap_or_else(|e| panic!("{e}"));
    // The one annex container the port names today: the entry resolves to
    // an annex service, not to a guessed machine.
    assert_eq!(r.service, provision::Service::Obeya);
    assert_eq!(r.user, y.user);
    assert_eq!(r.state, y.state);
    assert_eq!(r.state_mode, y.state_mode);
    assert_eq!(r.settings_dir, y.settings_dir);
    assert_eq!(r.config, y.config);
    assert_eq!(r.secrets, y.secrets);
    assert_eq!(r.key_file, y.key_file);
    assert_eq!(r.key_env, y.key_env);
    assert_eq!(r.key_words, y.key_words);
    assert_eq!(r.program, y.program);
    assert_eq!(r.unit, y.unit);
    assert_eq!(r.drop_ins, y.drop_ins);
    assert_eq!(r.status_sh, y.status_sh);
    assert_eq!(r.install_words, y.install_words);
    assert_eq!(r.user_words, y.user_words);
    assert_eq!(r.enable_words, y.enable_words);
    assert_eq!(r.restart_words, y.restart_words);
    assert_eq!(r.answer_words, y.answer_words);
    assert_eq!(r.turn_off_words, y.turn_off_words);
    assert_eq!(r.container_words, y.container_words);
    assert_eq!(r.no_sandbox_words, y.no_sandbox_words);
    assert_eq!(r.applied_words, y.applied_words);
    assert_eq!(r.served_route, y.served_route);
    assert_eq!(r.workshop_calls_words, y.workshop_calls_words);
    assert_eq!(r.workshop_needed_words, y.workshop_needed_words);
    assert_eq!(r.names_itself, Some(settings::view::annex::NAME));
    // Nothing of Obeya's data leaked into the entry's own words: the entry
    // says every word the container says of itself.
    assert_ne!(r.program, OBEYA.program);
    assert_ne!(r.state, OBEYA.state);
    assert_ne!(r.applied_words, OBEYA.applied_words);
}

/// Obeya's recipe is Obeya's entry, every field of it, and the two shared
/// parts: the packages every plant gets and the key header the workshop's
/// door reads. No field of the recipe is written at the call site.
#[test]
fn the_obeya_recipe_is_the_entry_it_holds() {
    let r = recipe(&OBEYA).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(r.service, provision::Service::Obeya);
    assert_eq!(r.user, OBEYA.user);
    assert_eq!(r.state, OBEYA.state);
    assert_eq!(r.settings_dir, OBEYA.settings_dir);
    assert_eq!(r.config, OBEYA.config);
    assert_eq!(r.secrets, OBEYA.secrets);
    assert_eq!(r.key_file, OBEYA.key_file);
    assert_eq!(r.key_env, OBEYA.key_env);
    assert_eq!(r.key_words, OBEYA.key_words);
    assert_eq!(r.program, OBEYA.program);
    assert_eq!(r.unit, OBEYA.unit);
    assert_eq!(r.served_route, OBEYA.served_route);
    assert_eq!(r.names_itself, Some(settings::view::annex::NAME));
    assert_eq!(r.header, settings::view::annex::ANNEX_KEY_HEADER);
}

/// An entry the host's port names no container for is refused, not applied
/// with a guessed machine: the port owns its set of containers.
#[test]
fn an_entry_the_port_cannot_name_is_refused() {
    let y = Spec {
        name: "yokoten",
        ..yokoten()
    };
    let e = match recipe(&y) {
        Ok(_) => panic!("an entry the port cannot name was accepted"),
        Err(e) => e,
    };
    assert!(
        e.contains("yokoten") && e.contains("names no service container"),
        "{e}"
    );
}

/// An entry named after a container of the port that is no annex is
/// refused, not applied to that container: the port answers for the
/// workshop and the wizard besides its annexes, and the off steps and the
/// bring up of a recipe act on the named container, so they must never
/// reach a container that is no annex (#2527 A2).
#[test]
fn an_entry_naming_a_container_that_is_no_annex_is_refused() {
    for name in [settings::WIZARD_NAME, settings::WORKSHOP_CONTAINER] {
        let y = Spec { name, ..yokoten() };
        let e = match recipe(&y) {
            Ok(_) => panic!("an entry naming the {name:?} container was accepted"),
            Err(e) => e,
        };
        assert!(e.contains(name) && e.contains("no annex"), "{e}");
    }
}

/// The refusal of such an entry rests on the kind the port gives the
/// name, not only on whether the registry happens to hold an entry of it:
/// the recipe's off steps and bring up act on the named container, so a
/// container the port answers for as no annex is refused by its kind, as
/// the recipe reads the kind first (#2527 A2).
#[test]
fn an_entry_naming_a_non_annex_service_is_refused_by_its_kind() {
    for name in [settings::WIZARD_NAME, settings::WORKSHOP_CONTAINER] {
        let y = Spec { name, ..yokoten() };
        let e = match recipe(&y) {
            Ok(_) => panic!("an entry naming the {name:?} container was accepted"),
            Err(e) => e,
        };
        assert!(
            e.contains(name) && e.contains("no annex") && e.contains("by its kind"),
            "{e}"
        );
    }
}

/// No name of the registry is one the host's port gives a container that
/// is no annex: every entry of it resolves to an annex service, whatever
/// else its data says. The port's answer is what the recipe acts on, so
/// this is the seam that must never drift (#2527 A2).
#[test]
fn no_registry_name_is_given_a_service_that_is_no_annex() {
    for entry in settings::view::annex::REGISTRY {
        let service = provision::Service::named(entry.name)
            .unwrap_or_else(|| panic!("the port names no container for {:?}", entry.name));
        assert!(
            matches!(service, provision::Service::Obeya),
            "the registry entry {:?} names a container the port gives as {service:?}, \
             which is no annex service",
            entry.name
        );
    }
}
