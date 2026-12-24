//! Who may enter a factory's sandbox (#1845), held to its laws over every
//! input of a small world: a login with write permission or more on the
//! factory's product repository, as GitHub answered at this connection, on
//! a factory whose sandbox is on; anyone and anything else stays out.

use sandbox::{Answer, Entry, LEAST, Why, before_asking, enter};
use tehas_ports::{AccountKind, Standing};

const STANDINGS: [Standing; 6] = [
    Standing::None,
    Standing::Read,
    Standing::Triage,
    Standing::Write,
    Standing::Maintain,
    Standing::Admin,
];

const KINDS: [AccountKind; 4] = [
    AccountKind::Ours,
    AccountKind::Bot,
    AccountKind::Person,
    AccountKind::Unknown,
];

/// Logins as an SSH client may give them: GitHub logins, and text that is
/// none, the shapes a path, a shell or an App's account would take among it,
/// and logins that only look like one: a Cyrillic 'о', a full-width 'ｏ' and
/// the Kelvin sign, which Unicode folds to 'k'.
const LOGINS: [&str; 18] = [
    "octo-person",
    "Octo-Person",
    "o",
    "a234567890123456789012345678901234567890",
    "",
    "-octo",
    "octo-",
    "octo--person",
    "person-1_acme",
    "_octo",
    "octo;id",
    "octo[bot]",
    "../octo",
    "octo person",
    "octo\n",
    "\u{43e}cto-person",
    "\u{ff4f}cto-person",
    "\u{212a}elvin",
];

const FACTORIES: [&str; 4] = ["acme-web", "acme-api", "ACME-WEB", ""];

fn opens() -> Vec<Vec<String>> {
    vec![
        vec![],
        vec!["acme-web".to_owned()],
        vec!["acme-api".to_owned(), "acme-web".to_owned()],
    ]
}

/// Every answer GitHub may give for `asked`: its own login in two cases,
/// another login, each kind and standing; no account; no answer.
fn answers(asked: &str) -> Vec<Answer> {
    let mut all = vec![Answer::NoAccount, Answer::Unread];
    for login in [
        asked.to_ascii_lowercase(),
        asked.to_owned(),
        "someone-else".to_owned(),
    ] {
        for kind in KINDS {
            for standing in STANDINGS {
                all.push(Answer::Read {
                    login: login.clone(),
                    kind,
                    standing,
                });
            }
        }
    }
    all
}

fn is_github_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !s.starts_with(['-', '_'])
}

/// Every input of the small world, with what it decides.
fn every() -> Vec<(&'static str, &'static str, Vec<String>, Answer, Entry)> {
    let mut all = Vec::new();
    for login in LOGINS {
        for factory in FACTORIES {
            for open in opens() {
                for answer in answers(login) {
                    let entry = enter(login, factory, &open, &answer);
                    all.push((login, factory, open.clone(), answer, entry));
                }
            }
        }
    }
    all
}

#[test]
fn in_exactly_when_every_condition_holds_and_out_otherwise() {
    // The law as one sentence: deny by default, and the one way in is
    // all of these at once.
    let mut ins = 0;
    for (login, factory, open, answer, entry) in every() {
        let should = is_github_login(login)
            && open.iter().any(|f| f == factory)
            && matches!(&answer, Answer::Read { login: theirs, kind, standing }
                if theirs.eq_ignore_ascii_case(login)
                    && *kind == AccountKind::Person
                    && *standing >= Standing::Write);
        assert_eq!(
            entry == Entry::In,
            should,
            "{login:?} on {factory:?} with {open:?} and {answer:?}: {entry:?}"
        );
        ins += usize::from(should);
    }
    assert!(ins > 0, "the world holds a way in, or the law says nothing");
}

#[test]
fn write_is_the_least_standing_that_enters() {
    assert_eq!(LEAST, Standing::Write);
    let open = vec!["acme-web".to_owned()];
    for standing in STANDINGS {
        let answer = Answer::Read {
            login: "octo-person".to_owned(),
            kind: AccountKind::Person,
            standing,
        };
        let entry = enter("octo-person", "acme-web", &open, &answer);
        match standing {
            Standing::Write | Standing::Maintain | Standing::Admin => {
                assert_eq!(entry, Entry::In, "{standing:?}");
            }
            // Read-only access is not let in, nor triage, which writes no
            // code.
            Standing::None | Standing::Read | Standing::Triage => {
                assert_eq!(entry, Entry::Out(Why::Below(standing)), "{standing:?}");
            }
        }
    }
}

#[test]
fn more_standing_never_shuts_a_login_out_and_less_never_lets_one_in() {
    for (login, factory, open, answer, entry) in every() {
        let Answer::Read {
            login: theirs,
            kind,
            standing,
        } = &answer
        else {
            continue;
        };
        for other in STANDINGS {
            let moved = Answer::Read {
                login: theirs.clone(),
                kind: *kind,
                standing: other,
            };
            let then = enter(login, factory, &open, &moved);
            if other >= *standing && entry == Entry::In {
                assert_eq!(then, Entry::In, "{answer:?} to {other:?}");
            }
            if other <= *standing && entry != Entry::In {
                assert_ne!(then, Entry::In, "{answer:?} to {other:?}");
            }
        }
    }
}

#[test]
fn no_answer_and_no_account_never_let_anyone_in() {
    for (login, factory, open, answer, entry) in every() {
        match answer {
            Answer::Unread | Answer::NoAccount => {
                assert_ne!(entry, Entry::In, "{login:?} on {factory:?} with {open:?}");
            }
            Answer::Read { .. } => {}
        }
    }
}

#[test]
fn a_factory_whose_sandbox_is_off_lets_no_one_in() {
    for (login, factory, open, answer, entry) in every() {
        if !open.iter().any(|f| f == factory) {
            assert_ne!(entry, Entry::In, "{login:?} on {factory:?} with {answer:?}");
        }
    }
    // A factory's name is matched as written: no fold of its case, and an
    // empty name is none.
    let open = vec!["acme-web".to_owned()];
    let write = Answer::Read {
        login: "octo-person".to_owned(),
        kind: AccountKind::Person,
        standing: Standing::Admin,
    };
    for factory in ["ACME-WEB", "acme-web ", "", "acme"] {
        assert_eq!(
            enter("octo-person", factory, &open, &write),
            Entry::Out(Why::Closed),
            "{factory:?}"
        );
    }
}

#[test]
fn only_a_persons_own_account_enters() {
    let open = vec!["acme-web".to_owned()];
    for kind in [AccountKind::Ours, AccountKind::Bot, AccountKind::Unknown] {
        let answer = Answer::Read {
            login: "octo-person".to_owned(),
            kind,
            standing: Standing::Admin,
        };
        assert_eq!(
            enter("octo-person", "acme-web", &open, &answer),
            Entry::Out(Why::NotAPerson),
            "{kind:?}"
        );
    }
    // GitHub's answer for another account than the login asked about
    // lets no one in, whatever it holds.
    let other = Answer::Read {
        login: "someone-else".to_owned(),
        kind: AccountKind::Person,
        standing: Standing::Admin,
    };
    assert_eq!(
        enter("octo-person", "acme-web", &open, &other),
        Entry::Out(Why::NotTheLogin)
    );
    // A login is one account whatever its case, as GitHub has it.
    let folded = Answer::Read {
        login: "octo-person".to_owned(),
        kind: AccountKind::Person,
        standing: Standing::Write,
    };
    assert_eq!(enter("Octo-Person", "acme-web", &open, &folded), Entry::In);
}

#[test]
fn text_that_is_no_github_login_is_out_before_github_is_asked() {
    let open = vec!["acme-web".to_owned()];
    for login in LOGINS.into_iter().filter(|l| !is_github_login(l)) {
        assert_eq!(
            before_asking(login, "acme-web", &open),
            Some(Why::NotALogin),
            "{login:?}"
        );
        // Whatever GitHub would say: an App's `[bot]` folded away, or an
        // answer for the text as it is.
        for answer in answers(login) {
            assert_eq!(
                enter(login, "acme-web", &open, &answer),
                Entry::Out(Why::NotALogin),
                "{login:?} with {answer:?}"
            );
        }
    }
}

#[test]
fn a_login_that_only_looks_like_one_is_out_whatever_github_says() {
    // GitHub logins are ASCII. A look-alike is no login, even when an
    // answer comes back for the account it imitates, or for itself.
    let open = vec!["acme-web".to_owned()];
    for (login, imitated) in [
        ("\u{43e}cto-person", "octo-person"),
        ("\u{ff4f}cto-person", "octo-person"),
        ("\u{212a}elvin", "kelvin"),
    ] {
        assert_eq!(
            before_asking(login, "acme-web", &open),
            Some(Why::NotALogin),
            "{login:?}"
        );
        for theirs in [imitated, login] {
            let answer = Answer::Read {
                login: theirs.to_owned(),
                kind: AccountKind::Person,
                standing: Standing::Admin,
            };
            assert_eq!(
                enter(login, "acme-web", &open, &answer),
                Entry::Out(Why::NotALogin),
                "{login:?} answered as {theirs:?}"
            );
        }
    }
}

#[test]
fn before_asking_refuses_what_the_decision_refuses_without_an_answer() {
    // The front door asks GitHub only when this says nothing; when it
    // says why, the decision says the same, whatever GitHub would answer.
    for (login, factory, open, answer, entry) in every() {
        match before_asking(login, factory, &open) {
            Some(why) => assert_eq!(entry, Entry::Out(why), "{answer:?}"),
            None => assert!(
                !matches!(entry, Entry::Out(Why::NotALogin | Why::Closed)),
                "{login:?} on {factory:?}: {entry:?}"
            ),
        }
    }
}

#[test]
fn each_connection_is_judged_on_its_own_answer() {
    // A person taken off the repository is out at the next connection:
    // the decision keeps nothing from an earlier one.
    let open = vec!["acme-web".to_owned()];
    let with = |standing| Answer::Read {
        login: "octo-person".to_owned(),
        kind: AccountKind::Person,
        standing,
    };
    assert_eq!(
        enter("octo-person", "acme-web", &open, &with(Standing::Write)),
        Entry::In
    );
    assert_eq!(
        enter("octo-person", "acme-web", &open, &with(Standing::None)),
        Entry::Out(Why::Below(Standing::None))
    );
    assert_eq!(
        enter("octo-person", "acme-web", &open, &Answer::Unread),
        Entry::Out(Why::Unread)
    );
}

#[test]
fn a_person_is_told_one_line_whatever_kept_them_out() {
    // What the person reads does not say whether the factory exists, has
    // its sandbox on, or what GitHub said of their account; the log line
    // does. Only a missing answer is told apart, since trying again may
    // help.
    let all = [
        Why::NotALogin,
        Why::Closed,
        Why::NoAccount,
        Why::NotTheLogin,
        Why::NotAPerson,
        Why::Below(Standing::None),
        Why::Below(Standing::Read),
        Why::Below(Standing::Triage),
    ];
    for why in all {
        assert_eq!(why.told(), Why::Closed.told(), "{why:?}");
    }
    assert_eq!(
        Why::Closed.told(),
        "you may not enter this sandbox: it takes write permission on the factory's product repository"
    );
    assert_eq!(
        Why::Unread.told(),
        "the code host did not answer whether you may enter; try again in a minute"
    );
    // The log names the reason.
    assert_eq!(
        Why::Below(Standing::Triage).to_string(),
        "the code host says the account may triage on the factory's product repository, and write is the least that enters"
    );
    assert_eq!(
        Why::Closed.to_string(),
        "the factory has no sandbox: industry.toml has no [sandbox], no factory has that name, or its own [sandbox] enabled is false"
    );
    let lines: Vec<String> = [
        Why::NotALogin,
        Why::Closed,
        Why::NoAccount,
        Why::Unread,
        Why::NotTheLogin,
        Why::NotAPerson,
        Why::Below(Standing::None),
        Why::Below(Standing::Read),
        Why::Below(Standing::Triage),
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    let mut unique = lines.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(
        unique.len(),
        lines.len(),
        "each reason its own line: {lines:#?}"
    );
}
