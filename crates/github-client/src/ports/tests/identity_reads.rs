//! Slice 4's identity reads over hand-made replays: an account by id or by
//! login, an organisation, whether an account can be assigned, and its
//! standing by the one rule of who may act.

use tehas_ports::{
    AccountId, AccountKind, Actor, At, Login, Outcome, PersonKey, Pool, Refusal, SignInCode,
    Standing, Unread,
};

use super::super::identity::{id_of, login, standing_of};
use super::reads::{PERSON, Played, Q, Read, answer, every_failure, ok, ours, played, sample};
use super::{C, REPO_PATH};

const PERSON_ID: &str = "101";
const BOT_ID: &str = "202";
const ORG_ID: &str = "303";

fn user(id: &str) -> Q {
    Q::Get(format!("/user/{id}"))
}

fn users(login: &str) -> Q {
    Q::Get(format!("/users/{login}"))
}

fn permission_of(login: &str) -> Q {
    Q::Get(format!("{REPO_PATH}/collaborators/{login}/permission"))
}

fn assignee(login: &str) -> Q {
    Q::Get(format!("{REPO_PATH}/assignees/{login}"))
}

/// GitHub's permission answer for the fixture's person: its `role_name`
/// written as given (a JSON text, `null`, or left out when None) beside the
/// legacy word.
fn permission(role: Option<&str>, word: &str) -> String {
    let role = role
        .map(|r| format!(r#""role_name":{r},"#))
        .unwrap_or_default();
    format!(
        r#"{{"permission":"{word}",{role}"user":{{"login":"Octo-Person","id":101,"type":"User"}}}}"#
    )
}

fn id(s: &str) -> AccountId {
    AccountId::new(s)
}

fn standing(p: &Played, who: &str) -> Result<Standing, Outcome> {
    p.identity(&ours()).standing(&id(who))
}

/// A role_name, a legacy word, and the standing they are.
type Row = (
    Option<&'static str>,
    Option<&'static str>,
    Result<Standing, Outcome>,
);

#[test]
fn the_rule_of_who_may_act_folds_every_role_github_sends() {
    let malformed = Err(Outcome::Unread(Unread::Malformed));
    let table: &[Row] = &[
        // A base role is its own level, whatever the legacy word says.
        (Some("admin"), Some("admin"), Ok(Standing::Admin)),
        (Some("maintain"), Some("write"), Ok(Standing::Maintain)),
        (Some("write"), Some("write"), Ok(Standing::Write)),
        (Some("triage"), Some("read"), Ok(Standing::Triage)),
        (Some("read"), Some("read"), Ok(Standing::Read)),
        (Some("none"), Some("none"), Ok(Standing::None)),
        // role_name and permission disagree: the lower reading, never
        // above role_name.
        (Some("triage"), Some("write"), Ok(Standing::Triage)),
        (Some("read"), Some("admin"), Ok(Standing::Read)),
        (Some("write"), Some("read"), Ok(Standing::Triage)),
        (Some("admin"), Some("write"), Ok(Standing::Maintain)),
        (Some("maintain"), Some("read"), Ok(Standing::Triage)),
        (Some("admin"), Some("none"), Ok(Standing::None)),
        // A base role with no legacy word: role_name decides.
        (Some("write"), None, Ok(Standing::Write)),
        (Some("maintain"), None, Ok(Standing::Maintain)),
        // A legacy word outside GitHub's four beside a base role.
        (Some("write"), Some("maintain"), malformed.clone()),
        (Some("admin"), Some(""), malformed.clone()),
        // A custom role is never above Read.
        (Some("release-manager"), Some("admin"), Ok(Standing::Read)),
        (Some("release-manager"), Some("write"), Ok(Standing::Read)),
        (Some("release-manager"), Some("maintain"), malformed.clone()),
        (Some("release-manager"), Some("read"), Ok(Standing::Read)),
        (Some("release-manager"), Some("none"), Ok(Standing::None)),
        (Some("release-manager"), None, malformed.clone()),
        // A base role in another case is no base role.
        (Some("Admin"), Some("admin"), Ok(Standing::Read)),
        (Some("WRITE"), Some("write"), Ok(Standing::Read)),
        // An empty role is a custom one.
        (Some(""), Some("admin"), Ok(Standing::Read)),
        (Some(""), Some("none"), Ok(Standing::None)),
        // No role named: the legacy word, GitHub's four alone.
        (None, Some("admin"), Ok(Standing::Admin)),
        (None, Some("write"), Ok(Standing::Write)),
        (None, Some("read"), Ok(Standing::Read)),
        (None, Some("none"), Ok(Standing::None)),
        (None, Some("maintain"), malformed.clone()),
        (None, Some("triage"), malformed.clone()),
        (None, Some(""), malformed.clone()),
        (None, None, malformed),
    ];
    for (role, word, want) in table {
        assert_eq!(&standing_of(*role, *word), want, "{role:?} {word:?}");
    }
}

/// tehas-45's final rule of who may act, the same in both repositories:
/// only `admin`, `write`, `read` and `none` are legacy words. Every row of
/// its table, for every base role and for a custom and an empty role.
#[test]
fn the_final_standing_rule_holds_every_row() {
    let malformed = Err(Outcome::Unread(Unread::Malformed));
    let base = [
        ("admin", Standing::Admin),
        ("maintain", Standing::Maintain),
        ("write", Standing::Write),
        ("triage", Standing::Triage),
        ("read", Standing::Read),
        ("none", Standing::None),
    ];
    let cap = [
        ("admin", Standing::Admin),
        ("write", Standing::Maintain),
        ("read", Standing::Triage),
        ("none", Standing::None),
    ];
    let not_words = ["maintain", "triage", "owner", "", "Write"];
    for (role, level) in base {
        // A base role with no word, or a null one: the role.
        assert_eq!(standing_of(Some(role), None), Ok(level), "{role} none");
        // A word among the four: the lower of the role and the word's cap.
        for (word, most) in cap {
            assert_eq!(
                standing_of(Some(role), Some(word)),
                Ok(level.min(most)),
                "{role} {word}"
            );
        }
        // Any other word, maintain and triage included: no answer.
        for word in not_words {
            assert_eq!(
                standing_of(Some(role), Some(word)),
                malformed,
                "{role} {word:?}"
            );
        }
    }
    for role in ["release-manager", ""] {
        // A custom or empty role: Read for a word that shows access.
        for word in ["admin", "write", "read"] {
            assert_eq!(
                standing_of(Some(role), Some(word)),
                Ok(Standing::Read),
                "{role:?} {word}"
            );
        }
        assert_eq!(standing_of(Some(role), Some("none")), Ok(Standing::None));
        // No word, or any other word, maintain and triage included.
        assert_eq!(standing_of(Some(role), None), malformed, "{role:?}");
        for word in not_words {
            assert_eq!(
                standing_of(Some(role), Some(word)),
                malformed,
                "{role:?} {word:?}"
            );
        }
    }
}

#[test]
fn a_role_and_a_word_that_disagree_take_the_lower_standing() {
    // GitHub folds maintain into write and triage into read: a word below
    // the role is an answer that cannot be read whole.
    assert_eq!(
        standing_of(Some("write"), Some("read")),
        Ok(Standing::Triage)
    );
    assert_eq!(standing_of(Some("read"), Some("admin")), Ok(Standing::Read));
    assert_eq!(
        standing_of(Some("triage"), Some("write")),
        Ok(Standing::Triage)
    );
    // GitHub's own answers agree, and read as their role.
    for (role, word, want) in [
        ("admin", "admin", Standing::Admin),
        ("maintain", "write", Standing::Maintain),
        ("write", "write", Standing::Write),
        ("triage", "read", Standing::Triage),
        ("read", "read", Standing::Read),
    ] {
        assert_eq!(standing_of(Some(role), Some(word)), Ok(want), "{role}");
    }
    let p = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        permission_of("Octo-Person").step(ok(&permission(Some(r#""write""#), "read"))),
    ]);
    assert_eq!(standing(&p, PERSON_ID), Ok(Standing::Triage));
    p.all_asked();
}

#[test]
fn standing_reads_the_account_then_its_permission_with_role_name_first() {
    // (role_name as written, legacy word, standing): a missing role_name,
    // a null one, a base role, a custom one, an empty one, and a role that
    // disagrees with the word.
    let cases: &[(Option<&str>, &str, Standing)] = &[
        (None, "admin", Standing::Admin),
        (None, "write", Standing::Write),
        (None, "read", Standing::Read),
        (None, "none", Standing::None),
        (Some("null"), "write", Standing::Write),
        (Some(r#""maintain""#), "write", Standing::Maintain),
        (Some(r#""triage""#), "write", Standing::Triage),
        (Some(r#""release-manager""#), "admin", Standing::Read),
        (Some(r#""""#), "write", Standing::Read),
        (Some(r#""release-manager""#), "none", Standing::None),
    ];
    for (role, word, want) in cases {
        let p = played(vec![
            user(PERSON_ID).step(ok(sample!("user_person.json"))),
            permission_of("Octo-Person").step(ok(&permission(*role, word))),
        ]);
        assert_eq!(standing(&p, PERSON_ID), Ok(*want), "{role:?} {word}");
        p.all_asked();
        assert_eq!(p.calls(Pool::Calls), 2);
    }
}

#[test]
fn a_role_name_of_another_type_is_unread() {
    let p = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        permission_of("Octo-Person").step(ok(&permission(Some("7"), "admin"))),
    ]);
    assert_eq!(
        standing(&p, PERSON_ID),
        Err(Outcome::Unread(Unread::Malformed))
    );
}

#[test]
fn an_organisation_and_an_apps_account_stand_nowhere_with_one_request() {
    for (who, sample) in [
        (ORG_ID, sample!("user_org.json")),
        (BOT_ID, sample!("user_bot.json")),
    ] {
        let p = played(vec![user(who).step(ok(sample))]);
        assert_eq!(standing(&p, who), Ok(Standing::None), "{who}");
        p.all_asked();
        assert_eq!(p.calls(Pool::Calls), 1);
    }
}

#[test]
fn a_permission_found_nowhere_is_not_found_never_none() {
    let p = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        permission_of("Octo-Person").step(answer(404, r#"{"message":"Not Found"}"#)),
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
    ]);
    assert_eq!(standing(&p, PERSON_ID), Err(Outcome::NotFound));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 3);
}

#[test]
fn an_account_renamed_between_the_reads_is_inconsistent() {
    let p = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        permission_of("Octo-Person").step(answer(404, r#"{"message":"Not Found"}"#)),
        user(PERSON_ID).step(ok(sample!("user_person_renamed.json"))),
    ]);
    assert_eq!(
        standing(&p, PERSON_ID),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    p.all_asked();
    // A permission answer of another account is not this one's.
    let other =
        r#"{"permission":"admin","role_name":"admin","user":{"login":"Octo-Person","id":999}}"#;
    let p = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        permission_of("Octo-Person").step(ok(other)),
    ]);
    assert_eq!(
        standing(&p, PERSON_ID),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

#[test]
fn an_account_answer_of_another_id_is_inconsistent() {
    let p = played(vec![user(BOT_ID).step(ok(sample!("user_person.json")))]);
    let got = p.identity(&ours()).account(&id(BOT_ID));
    assert_eq!(got, Err(Outcome::Unread(Unread::Inconsistent)));
}

#[test]
fn an_id_github_never_gives_and_an_anonymous_ask_send_nothing() {
    let p = played(Vec::new());
    for bad in ["", "0", "007", "+7", "-7", "alice", "18446744073709551616"] {
        assert_eq!(
            id_of(&id(bad)),
            Err(Outcome::Refused(Refusal::Invalid)),
            "{bad}"
        );
        assert_eq!(
            standing(&p, bad),
            Err(Outcome::Refused(Refusal::Invalid)),
            "{bad}"
        );
    }
    let mut anon = p.identity(&Actor::Anonymous);
    assert_eq!(anon.standing(&id(PERSON_ID)), Err(Outcome::Forbidden));
    assert_eq!(anon.assignable(&id(PERSON_ID)), Err(Outcome::Forbidden));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 0);
}

#[test]
fn an_account_by_id_is_a_person_a_bot_or_an_organisation() {
    let cases = [
        (
            PERSON_ID,
            sample!("user_person.json"),
            "octo-person",
            AccountKind::Person,
        ),
        (BOT_ID, sample!("user_bot.json"), "helper", AccountKind::Bot),
        (
            ORG_ID,
            sample!("user_org.json"),
            "acme",
            AccountKind::Unknown,
        ),
    ];
    for (who, sample, name, kind) in cases {
        let p = played(vec![user(who).step(ok(sample))]);
        let a = p.identity(&ours()).account(&id(who)).expect("the account");
        assert_eq!(a.login.as_str(), name);
        assert_eq!(a.kind, kind);
        assert_eq!(a.id, Some(id(who)));
        assert_eq!(p.calls(Pool::Calls), 1);
        p.all_asked();
    }
}

#[test]
fn a_bots_two_spellings_fold_to_one_login() {
    assert_eq!(login("helper[bot]"), (Login::new("helper"), true));
    assert_eq!(login("helper"), (Login::new("helper"), false));
    assert_eq!(login("Helper[BOT]").0, login("helper").0);
    // Asked by either spelling, the account is the App's, with one login.
    let by_rest = played(vec![
        users("helper%5Bbot%5D").step(ok(sample!("user_bot.json"))),
    ]);
    let a = by_rest
        .identity(&ours())
        .account_by_login(&Login::new("helper[bot]"))
        .expect("the App by its REST spelling");
    assert_eq!(by_rest.calls(Pool::Calls), 1);
    let by_graphql = played(vec![
        users("helper").step(answer(404, r#"{"message":"Not Found"}"#)),
        users("helper%5Bbot%5D").step(ok(sample!("user_bot.json"))),
    ]);
    let b = by_graphql
        .identity(&ours())
        .account_by_login(&Login::new("helper"))
        .expect("the App by its GraphQL spelling");
    by_graphql.all_asked();
    assert_eq!(by_graphql.calls(Pool::Calls), 2);
    assert_eq!(a, b);
    assert_eq!(a.login.as_str(), "helper");
    assert_eq!(a.kind, AccountKind::Bot);
}

#[test]
fn an_account_by_login_is_a_person_or_a_bot_never_an_organisation() {
    let p = played(vec![
        users("octo-person").step(ok(sample!("user_person.json"))),
    ]);
    let a = p
        .identity(&ours())
        .account_by_login(&Login::new("Octo-Person"))
        .expect("the person");
    assert_eq!(
        (a.login.as_str(), a.kind),
        ("octo-person", AccountKind::Person)
    );
    assert_eq!(a.id, Some(id(PERSON_ID)));
    assert_eq!(p.calls(Pool::Calls), 1);
    let org = played(vec![users("acme").step(ok(sample!("user_org.json")))]);
    assert_eq!(
        org.identity(&ours()).account_by_login(&Login::new("acme")),
        Err(Outcome::NotFound)
    );
    let none = played(vec![
        users("nobody").step(answer(404, r#"{"message":"Not Found"}"#)),
        users("nobody%5Bbot%5D").step(answer(404, r#"{"message":"Not Found"}"#)),
    ]);
    assert_eq!(
        none.identity(&ours())
            .account_by_login(&Login::new("nobody")),
        Err(Outcome::NotFound)
    );
    none.all_asked();
    // GitHub answering another login than the one asked is not that account.
    let other = played(vec![users("octo").step(ok(sample!("user_person.json")))]);
    assert_eq!(
        other
            .identity(&ours())
            .account_by_login(&Login::new("octo")),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

#[test]
fn an_organisation_is_told_from_a_person_and_a_bot() {
    let cases = [
        (
            "acme",
            vec![users("acme").step(ok(sample!("user_org.json")))],
            true,
        ),
        (
            "octo-person",
            vec![users("octo-person").step(ok(sample!("user_person.json")))],
            false,
        ),
        (
            "helper",
            vec![
                users("helper").step(answer(404, r#"{"message":"Not Found"}"#)),
                users("helper%5Bbot%5D").step(ok(sample!("user_bot.json"))),
            ],
            false,
        ),
    ];
    for (name, steps, want) in cases {
        let p = played(steps);
        assert_eq!(
            p.identity(&ours()).is_organisation(&Login::new(name)),
            Ok(want),
            "{name}"
        );
        p.all_asked();
    }
}

#[test]
fn assignable_is_githubs_check_held_to_one_login() {
    let yes = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        assignee("Octo-Person").step(answer(204, "")),
    ]);
    assert_eq!(yes.identity(&ours()).assignable(&id(PERSON_ID)), Ok(true));
    yes.all_asked();
    assert_eq!(yes.calls(Pool::Calls), 2);
    let no = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        assignee("Octo-Person").step(answer(404, r#"{"message":"Not Found"}"#)),
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        Q::Get(REPO_PATH.to_owned()).step(ok(sample!("repo.json"))),
    ]);
    assert_eq!(no.identity(&ours()).assignable(&id(PERSON_ID)), Ok(false));
    no.all_asked();
    assert_eq!(no.calls(Pool::Calls), 4);
    // GitHub answers 404 too for a project this handle cannot see: that is
    // no "no".
    let unseen = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        assignee("Octo-Person").step(answer(404, r#"{"message":"Not Found"}"#)),
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        Q::Get(REPO_PATH.to_owned()).step(answer(404, r#"{"message":"Not Found"}"#)),
    ]);
    assert_eq!(
        unseen.identity(&ours()).assignable(&id(PERSON_ID)),
        Err(Outcome::NotFound)
    );
    unseen.all_asked();
    let moved = played(vec![
        user(PERSON_ID).step(ok(sample!("user_person.json"))),
        assignee("Octo-Person").step(answer(404, r#"{"message":"Not Found"}"#)),
        user(PERSON_ID).step(ok(sample!("user_person_renamed.json"))),
    ]);
    assert_eq!(
        moved.identity(&ours()).assignable(&id(PERSON_ID)),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    moved.all_asked();
}

#[test]
fn every_identity_read_fails_as_its_named_outcome_on_each_request() {
    let reads = [
        Read {
            name: "standing",
            steps: vec![
                (user(PERSON_ID), ok(sample!("user_person.json"))),
                (
                    permission_of("Octo-Person"),
                    ok(&permission(Some(r#""write""#), "write")),
                ),
            ],
            run: |p| standing(p, PERSON_ID).map(|_| ()),
            unlike: vec![(1, "404")],
        },
        Read {
            name: "account",
            steps: vec![(user(PERSON_ID), ok(sample!("user_person.json")))],
            run: |p| p.identity(&ours()).account(&id(PERSON_ID)).map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "account_by_login",
            steps: vec![(users("octo-person"), ok(sample!("user_person.json")))],
            run: |p| {
                p.identity(&ours())
                    .account_by_login(&Login::new("octo-person"))
                    .map(|_| ())
            },
            unlike: vec![(0, "404")],
        },
        Read {
            name: "is_organisation",
            steps: vec![(users("helper%5Bbot%5D"), ok(sample!("user_bot.json")))],
            run: |p| {
                p.identity(&ours())
                    .is_organisation(&Login::new("helper[bot]"))
                    .map(|_| ())
            },
            unlike: Vec::new(),
        },
        Read {
            name: "assignable",
            steps: vec![
                (user(PERSON_ID), ok(sample!("user_person.json"))),
                (assignee("Octo-Person"), answer(204, "")),
            ],
            run: |p| p.identity(&ours()).assignable(&id(PERSON_ID)).map(|_| ()),
            // A 204 has no body to read.
            unlike: vec![(1, "404"), (1, "malformed")],
        },
        Read {
            name: "me as a person",
            steps: vec![(Q::Get("/user".to_owned()), ok(sample!("user_person.json")))],
            run: |p| {
                p.identity(&Actor::Person(PersonKey::new(PERSON)))
                    .me()
                    .map(|_| ())
            },
            unlike: Vec::new(),
        },
    ];
    for read in &reads {
        every_failure(read);
    }
}

#[test]
fn a_credential_github_refuses_is_told_once() {
    let refused = || answer(401, r#"{"message":"Bad credentials"}"#);
    let person = played(vec![user(PERSON_ID).step(refused())]);
    let got = person
        .identity(&Actor::Person(PersonKey::new(PERSON)))
        .account(&id(PERSON_ID));
    assert_eq!(got, Err(Outcome::SignedOut));
    assert_eq!(person.told(), 1);
    let ours_refused = played(vec![user(PERSON_ID).step(refused())]);
    assert!(ours_refused.token_kept());
    let got = ours_refused.identity(&ours()).account(&id(PERSON_ID));
    assert_eq!(got, Err(Outcome::SignedOut));
    assert!(!ours_refused.token_kept(), "the refused token is dropped");
    assert_eq!(ours_refused.told(), 0);
}

#[test]
fn a_sign_in_is_not_finished_here_yet() {
    let p = played(Vec::new());
    let got = p
        .identity(&ours())
        .signed_in(&SignInCode::new("code"))
        .map(|_| ());
    assert_eq!(got, Err(Outcome::Refused(Refusal::Unsupported)));
    p.all_asked();
}

#[test]
fn past_the_deadline_every_identity_read_times_out_with_no_request() {
    let p = played(Vec::new());
    let view = p.site.until_at(At::new(net::now() - 1));
    let mut h = view
        .identity_until(&ours(), C, view.deadline())
        .expect("a handle of the view");
    let timeout = Outcome::Unavailable {
        why: tehas_ports::Passing::Timeout,
        sent: tehas_ports::Sent::No,
    };
    let answers = [
        h.standing(&id(PERSON_ID)).map(|_| ()),
        h.account(&id(PERSON_ID)).map(|_| ()),
        h.account_by_login(&Login::new("octo-person")).map(|_| ()),
        h.is_organisation(&Login::new("acme")).map(|_| ()),
        h.assignable(&id(PERSON_ID)).map(|_| ()),
    ];
    for a in answers {
        assert_eq!(a, Err(timeout.clone()));
    }
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 0);
}

/// An App and an organisation of one slug, as tehas-app's are: the
/// organisation `tehas-app` (344514095) and the App's bot account
/// `tehas-app[bot]` (347290281). The bot is found by its full login alone;
/// the bare slug names the organisation, which is no account a login
/// resolves to (I4 slice 16: millwright asks the full login, never the
/// slug folded from it).
#[test]
fn an_apps_bot_is_found_by_its_full_login_when_an_organisation_has_its_slug() {
    let org = r#"{"login":"tehas-app","id":344514095,"type":"Organization"}"#;
    let bot = r#"{"login":"tehas-app[bot]","id":347290281,"type":"Bot"}"#;
    let full = played(vec![users("tehas-app%5Bbot%5D").step(ok(bot))]);
    let a = full
        .identity(&ours())
        .account_by_login(&Login::new("tehas-app[bot]"))
        .expect("the App's bot by its full login");
    full.all_asked();
    assert_eq!(a.kind, AccountKind::Bot);
    assert_eq!(a.id, Some(id("347290281")));
    let bare = played(vec![users("tehas-app").step(ok(org))]);
    assert_eq!(
        bare.identity(&ours())
            .account_by_login(&Login::new("tehas-app")),
        Err(Outcome::NotFound),
        "the bare slug is the organisation's, never the bot's"
    );
}
