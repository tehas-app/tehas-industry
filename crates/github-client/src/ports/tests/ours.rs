//! Which accounts the adapter answers `Ours`, tehas's one rule (#3028): an
//! account GitHub types `Bot` whose id is the user id of the App's bot
//! account, and no other. The login decides nothing. Each case is read on
//! every path that builds an account: REST's account by id and by login,
//! GraphQL's change author, editor and merger, a person's `me`, and the
//! factory's own `me`.

use tehas_ports::{
    AccountId, AccountKind, Actor, Bound, Kept, Login, Outcome, PersonKey, SiteId, TokenStore,
    Unread,
};

use super::super::identity::account_of;
use super::REPO;
use super::code_host_reads::{changes_q, every, page, pr, who};
use super::reads::{PERSON, Played, Q, ok, ours, played_with_bot};
use crate::encoded;

/// The App's slug, as both of GitHub's spellings hold it.
const SLUG: &str = "acme-factory";
/// The user id of the App's bot account.
const BOT_ID: u64 = 900;

/// An account as a case gives it: GitHub's type word, its login and its
/// id, the type and the id each maybe missing.
#[derive(Clone, Copy, Debug)]
struct Who {
    is: Option<&'static str>,
    login: &'static str,
    id: Option<u64>,
}

fn case(is: Option<&'static str>, login: &'static str, id: Option<u64>) -> Who {
    Who { is, login, id }
}

impl Who {
    fn json(&self, type_key: &str, id_key: &str) -> String {
        let mut fields = vec![format!(r#""login":"{}""#, self.login)];
        if let Some(is) = self.is {
            fields.push(format!(r#""{type_key}":"{is}""#));
        }
        if let Some(id) = self.id {
            fields.push(format!(r#""{id_key}":{id}"#));
        }
        format!("{{{}}}", fields.join(","))
    }

    /// REST's spelling of the account.
    fn rest(&self) -> String {
        self.json("type", "id")
    }

    /// GraphQL's spelling of the account.
    fn graphql(&self) -> String {
        self.json("__typename", "databaseId")
    }
}

type Read = Result<AccountKind, Outcome>;

fn kind_of(p: &Played, got: Result<tehas_ports::Account, Outcome>) -> Read {
    p.all_asked();
    got.map(|a| a.kind)
}

/// REST's account by id: `/user/<id>`. An id of 0 is none GitHub gives,
/// so it is asked of nobody.
fn by_id(bot: Option<u64>, w: Who) -> Read {
    let id = w.id.unwrap_or(BOT_ID);
    let steps = if id == 0 {
        Vec::new()
    } else {
        vec![Q::Get(format!("/user/{id}")).step(ok(&w.rest()))]
    };
    let p = played_with_bot(steps, bot);
    let got = p.identity(&ours()).account(&AccountId::new(id.to_string()));
    kind_of(&p, got)
}

/// REST's account by login: `/users/<login>`, asked as the case spells it.
fn by_login(bot: Option<u64>, w: Who) -> Read {
    let p = played_with_bot(
        vec![Q::Get(format!("/users/{}", encoded(w.login))).step(ok(&w.rest()))],
        bot,
    );
    let got = p.identity(&ours()).account_by_login(&Login::new(w.login));
    kind_of(&p, got)
}

/// GraphQL's merged pull request with the case as its author, editor and
/// merger: each account's kind, or the read's failure.
fn in_changes(bot: Option<u64>, w: Who) -> Vec<(&'static str, Read)> {
    let person = who("User", "Octo-Person", 101);
    let node = pr(2, "MERGED", &[], &w.graphql()).replace(&person, &w.graphql());
    let filter = every();
    let p = played_with_bot(
        vec![changes_q(&filter, None).step(ok(&page(1, None, &[node], None)))],
        bot,
    );
    let got = p
        .code_host(&ours())
        .changes(&filter, Bound::new(10).expect("a bound"));
    p.all_asked();
    let digest = match got {
        Ok(whole) => whole.items()[0].clone(),
        Err(o) => {
            return ["change author", "change editor", "change merger"]
                .map(|path| (path, Err(o.clone())))
                .to_vec();
        }
    };
    let kind = |a: Option<&tehas_ports::Account>| a.map(|a| a.kind).ok_or(Outcome::NotFound);
    let merger = match &digest.state {
        tehas_ports::ChangeState::Merged { by, .. } => kind(by.as_ref()),
        _ => Err(Outcome::NotFound),
    };
    vec![
        ("change author", kind(digest.author.as_ref())),
        ("change editor", kind(digest.editor.as_ref())),
        ("change merger", merger),
    ]
}

/// A person's `me`: `/user` with their session.
fn person_me(bot: Option<u64>, w: Who) -> Read {
    let p = played_with_bot(vec![Q::Get("/user".to_owned()).step(ok(&w.rest()))], bot);
    let got = p.identity(&Actor::Person(PersonKey::new(PERSON))).me();
    kind_of(&p, got)
}

/// The kind of `w` on every path but the factory's `me`, each named, read
/// by a site given `bot`.
fn kinds(bot: Option<u64>, w: Who) -> Vec<(&'static str, Read)> {
    let mut all = vec![
        ("account_of", Ok(account_of(w.login, w.is, w.id, bot).kind)),
        ("account by id", by_id(bot, w)),
        ("account by login", by_login(bot, w)),
        ("a person's me", person_me(bot, w)),
    ];
    all.extend(in_changes(bot, w));
    all
}

/// `w` is `Ours` on no path. A path may fail to read it at all, as REST
/// does an account with no type or no id: that is no `Ours` either.
fn never_ours(bot: Option<u64>, w: Who) {
    for (path, kind) in kinds(bot, w) {
        assert_ne!(kind, Ok(AccountKind::Ours), "{path}: {w:?}, bot {bot:?}");
    }
}

/// `w` is `Ours` on every path.
fn always_ours(bot: Option<u64>, w: Who) {
    for (path, kind) in kinds(bot, w) {
        assert_eq!(kind, Ok(AccountKind::Ours), "{path}: {w:?}, bot {bot:?}");
    }
}

#[test]
fn the_bots_account_is_ours_in_both_spellings_when_its_id_matches() {
    // REST spells the App's account `<slug>[bot]`, GraphQL `<slug>`.
    always_ours(
        Some(BOT_ID),
        case(Some("Bot"), "acme-factory[bot]", Some(BOT_ID)),
    );
    always_ours(Some(BOT_ID), case(Some("Bot"), SLUG, Some(BOT_ID)));
}

#[test]
fn a_renamed_apps_bot_with_the_right_id_is_ours() {
    always_ours(
        Some(BOT_ID),
        case(Some("Bot"), "renamed-factory[bot]", Some(BOT_ID)),
    );
}

#[test]
fn a_bot_with_the_slug_and_another_id_or_none_is_not_ours() {
    never_ours(Some(BOT_ID), case(Some("Bot"), SLUG, Some(7)));
    never_ours(
        Some(BOT_ID),
        case(Some("Bot"), "acme-factory[bot]", Some(7)),
    );
    never_ours(Some(BOT_ID), case(Some("Bot"), SLUG, None));
}

#[test]
fn a_person_an_organisation_or_a_mannequin_holding_the_slug_is_not_ours() {
    for is in ["User", "Organization", "Mannequin", "EnterpriseUserAccount"] {
        never_ours(Some(BOT_ID), case(Some(is), SLUG, Some(BOT_ID)));
        never_ours(
            Some(BOT_ID),
            case(Some(is), "acme-factory[bot]", Some(BOT_ID)),
        );
    }
}

#[test]
fn an_untyped_account_holding_the_slug_is_not_ours() {
    never_ours(Some(BOT_ID), case(None, SLUG, Some(BOT_ID)));
    never_ours(Some(BOT_ID), case(None, "acme-factory[bot]", Some(BOT_ID)));
    // Where it is read at all, it is no more than a bot by its spelling.
    let a = account_of("acme-factory[bot]", None, Some(BOT_ID), Some(BOT_ID));
    assert_eq!(a.kind, AccountKind::Bot);
}

#[test]
fn with_no_bot_id_known_nothing_is_ours() {
    never_ours(None, case(Some("Bot"), "acme-factory[bot]", Some(BOT_ID)));
    never_ours(None, case(Some("Bot"), SLUG, Some(BOT_ID)));
}

#[test]
fn with_a_bot_id_of_zero_nothing_is_ours() {
    never_ours(Some(0), case(Some("Bot"), "acme-factory[bot]", Some(0)));
    never_ours(Some(0), case(Some("Bot"), SLUG, Some(0)));
}

// ----- the factory's own `me` -----

/// The factory's `me` on a site given `bot`, the App's login kept as
/// `slug[bot]`, GitHub answering its bot account as `w`; then, with
/// `then`, an account read by that id, GitHub typing it `Bot`.
fn me(bot: Option<u64>, slug: &str, w: Who, then: Option<u64>) -> (Read, Option<Read>) {
    let path = format!("/users/{}", encoded(&format!("{slug}[bot]")));
    let mut steps = vec![Q::Get(path).step(ok(&w.rest()))];
    if let Some(id) = then {
        let later = case(Some("Bot"), "acme-factory[bot]", Some(id));
        steps.push(Q::Get(format!("/user/{id}")).step(ok(&later.rest())));
    }
    let p = played_with_bot(steps, bot);
    p.tokens
        .keep_fact(&SiteId::new(REPO), Kept::Me, &format!("{slug}[bot]"));
    let mut h = p.identity(&ours());
    let got = h.me();
    if let Ok(a) = &got {
        assert_eq!(a.login.as_str(), login_of(w.login), "{w:?}");
        assert_eq!(a.id, w.id.map(|n| AccountId::new(n.to_string())));
    }
    let later = then.map(|id| h.account(&AccountId::new(id.to_string())).map(|a| a.kind));
    p.all_asked();
    (got.map(|a| a.kind), later)
}

/// A login as the adapter folds it: `name[bot]` is `name`.
fn login_of(spelling: &str) -> &str {
    spelling.strip_suffix("[bot]").unwrap_or(spelling)
}

#[test]
fn me_is_ours_when_github_types_the_bots_account_bot_with_its_id() {
    let w = case(Some("Bot"), "acme-factory[bot]", Some(BOT_ID));
    assert_eq!(me(Some(BOT_ID), SLUG, w, None).0, Ok(AccountKind::Ours));
    // A renamed App: its login kept as GitHub now names it, its id the same.
    let w = case(Some("Bot"), "renamed-factory[bot]", Some(BOT_ID));
    assert_eq!(
        me(Some(BOT_ID), "renamed-factory", w, None).0,
        Ok(AccountKind::Ours)
    );
}

#[test]
fn me_with_another_id_than_the_site_was_given_is_not_ours() {
    let w = case(Some("Bot"), "acme-factory[bot]", Some(7));
    let (got, later) = me(Some(BOT_ID), SLUG, w, Some(7));
    assert_eq!(got, Ok(AccountKind::Bot));
    // The id the program gave stands: a read never replaces it.
    assert_eq!(later, Some(Ok(AccountKind::Bot)));
}

#[test]
fn me_holding_the_slug_but_not_a_bot_is_not_ours_and_teaches_no_id() {
    for is in ["User", "Organization", "Mannequin"] {
        let w = case(Some(is), "acme-factory[bot]", Some(BOT_ID));
        let (got, later) = me(None, SLUG, w, Some(BOT_ID));
        assert_ne!(got, Ok(AccountKind::Ours), "{is}");
        assert_eq!(later, Some(Ok(AccountKind::Bot)), "{is}");
    }
    // An untyped answer does not read.
    let w = case(None, "acme-factory[bot]", Some(BOT_ID));
    assert_eq!(
        me(None, SLUG, w, None).0,
        Err(Outcome::Unread(Unread::Malformed))
    );
}

#[test]
fn me_of_another_login_than_asked_is_inconsistent() {
    let w = case(Some("Bot"), "someone-else[bot]", Some(BOT_ID));
    assert_eq!(
        me(None, SLUG, w, None).0,
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

#[test]
fn me_learns_the_bots_id_for_every_later_read() {
    // No id given: an account read before `me` is a bot, one after `me`
    // has read the bot's account from GitHub is ours.
    let bot = case(Some("Bot"), "acme-factory[bot]", Some(BOT_ID));
    let users = format!("/users/{}", encoded("acme-factory[bot]"));
    let user = format!("/user/{BOT_ID}");
    let p = played_with_bot(
        vec![
            Q::Get(user.clone()).step(ok(&bot.rest())),
            Q::Get(users).step(ok(&bot.rest())),
            Q::Get(user).step(ok(&bot.rest())),
        ],
        None,
    );
    p.tokens
        .keep_fact(&SiteId::new(REPO), Kept::Me, "acme-factory[bot]");
    let id = AccountId::new(BOT_ID.to_string());
    let mut h = p.identity(&ours());
    assert_eq!(h.account(&id).map(|a| a.kind), Ok(AccountKind::Bot));
    assert_eq!(h.me().map(|a| a.kind), Ok(AccountKind::Ours));
    assert_eq!(h.account(&id).map(|a| a.kind), Ok(AccountKind::Ours));
    p.all_asked();
}
