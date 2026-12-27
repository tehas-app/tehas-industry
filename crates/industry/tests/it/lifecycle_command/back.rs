//! `industry factory create` as a person types it at a tag that is older than
//! the release on the machine.

use super::*;

/// The client of a machine that runs, whose link names `link` and whose
/// factory says that it runs `says`. Each call is a line of `log`, and one that is no question
/// of these is refused.
fn machine_at(link: &str, says: &str, log: &Path) -> String {
    format!(
        "printf '%s\\n' \"$*\" >> '{log}'\n\
         case \"$*\" in\n\
         *'query /1.0/instances/a/state'*) echo '{{\"status\":\"Running\",\"status_code\":103}}' ;;\n\
         *'tehas api --json'*) echo '{{\"api\":1,\"tehas\":\"{says}\",\"repo\":\"acme/a\",\"features\":[\"limit\"]}}' ;;\n\
         *readlink*) echo versions/{link} ;;\n\
         *'test -e'*) exit 0 ;;\n\
         *) echo 'Error: not allowed in this test' >&2; exit 1 ;;\n\
         esac\n",
        log = log.display()
    )
}

/// The exit of a setting, the upgrade that goes back, and nothing asked of the
/// machine but its state, its release and whether an instance is there. At the
/// machine's own release the create goes on to its next question.
#[test]
fn a_create_at_an_older_tag_exits_78_and_changes_nothing() {
    for (tag, refused) in [("v2.2.1", true), ("v2.2.2", false)] {
        let d = Checkout::release(tag);
        let log = d.root.join("asked");
        let machine = machine_at("v2.2.2", "v2.2.2", &log);
        let (code, err) = typed(&d, &["create", "a"], &[], &machine, my_uid());
        let way = "a: its settings have the tag v2.2.1 and it runs tehas v2.2.2, which is newer";
        assert_eq!(err.contains(way), refused, "{tag}: {err}");
        assert_eq!(code == 78, refused, "{tag}: {code}: {err}");
        if refused {
            for part in [
                "nothing was changed",
                "sudo industry factory upgrade a --tag v2.2.1",
            ] {
                assert!(err.contains(part), "{part}: {err}");
            }
            let asked = std::fs::read_to_string(&log).unwrap();
            let reads = ["/state", "/tehas api --json", "readlink", "test -e"];
            for line in asked.lines() {
                assert!(reads.iter().any(|read| line.contains(read)), "{asked}");
            }
        }
        assert_eq!(d.factory(), factory_toml(&d.client_dir(), tag));
    }
}

/// A create that stopped after it moved the machine's link leaves the link
/// ahead of the factory. The factory says the tag of its settings, so the
/// create goes on to its next question.
#[test]
fn a_create_goes_on_where_only_the_link_is_ahead() {
    let d = Checkout::release("v2.2.1");
    let log = d.root.join("asked");
    let machine = machine_at("v2.2.2", "v2.2.1", &log);
    let (code, err) = typed(&d, &["create", "a"], &[], &machine, my_uid());
    assert_ne!(code, 78, "{err}");
    assert!(!err.contains("which is newer"), "{err}");
    let asked = std::fs::read_to_string(&log).unwrap();
    assert!(asked.contains("readlink"), "{asked}");
    let reads = ["/state", "/tehas api --json", "readlink", "test -e"];
    let on = |line: &str| !reads.iter().any(|read| line.contains(read));
    assert!(
        asked.lines().any(on),
        "it stopped at its first questions: {asked}"
    );
}
