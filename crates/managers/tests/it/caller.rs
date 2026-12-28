//! The names of the seats, both ways.

use managers::{Manager, caller, of_caller};

use crate::support::project;

#[test]
fn each_seat_reads_back() {
    for (who, name) in [
        (Manager::Program, "manager:program"),
        (project("acme-web"), "manager:project:acme-web"),
        // A factory with a word of the names as its own name.
        (project("program"), "manager:project:program"),
        (project("project"), "manager:project:project"),
        (project("manager"), "manager:project:manager"),
    ] {
        assert_eq!(caller(&who), name);
        assert_eq!(of_caller(name), Some(who), "{name}");
        // No factory's name has it, so no factory is called so.
        assert!(name.contains(':'));
    }
}

/// A factory's name has no `:`, so a text with one more is no seat's.
#[test]
fn another_text_is_no_seat() {
    for name in [
        "",
        "program",
        "acme-web",
        "manager",
        "manager:",
        "manager:acme-web",
        "manager:program:",
        "manager:program:acme-web",
        "manager:project",
        "manager:project:",
        "manager:project:acme:web",
        "manager:project:Acme",
        "manager:project:acme/web",
        "Manager:program",
        " manager:program",
        "manager:program\n",
        "millwright",
    ] {
        assert_eq!(of_caller(name), None, "{name:?}");
    }
}
