//! The credential port: the App's facts, a token of the App narrowed to
//! one project and one scope, the exchange of a finished sign-in for a
//! person's token, and the making of a new App. One trait,
//! `Credentials`, and the holder of the long-lived credentials beside
//! it. Every call is one project's call: the adapter makes one
//! connection and one instance per call and keeps nothing between two.

use serde::{Deserialize, Serialize};

use crate::ids::opaque;
use crate::{
    Account, Got, Login, ProjectId, ProjectName, Reports, Scope, Secret, SignInCode, Token, WebLink,
};

opaque!(
    /// What the page that makes a new App hands back, once, for
    /// `Credentials::app_made`.
    SetupCode
);

/// The App itself: its account, what it holds on it, the accounts it is
/// installed on, and whether it is installed on this instance's project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AppFacts {
    /// The App's own account.
    pub account: Account,
    /// Each permission the App holds and its level, in the site's words.
    pub grants: Vec<(String, String)>,
    /// The accounts the App is installed on.
    pub on: Vec<Login>,
    /// Whether the App is installed on this instance's project.
    pub here: bool,
    /// Whether the upstream that answered knows the scope words of a
    /// container's calls ([`read_app`]); false where no upstream did.
    pub container_words: bool,
    /// The factory release whose stored queries the upstream that answered
    /// knows; None where no upstream did or it did not say so readably.
    pub knows: Option<Knows>,
}

/// The factory release an industry holds the adapter of: it passes on the
/// stored queries of that release and refuses any other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Knows {
    /// The release, as its tag reads.
    pub release: String,
    /// The sha256 of the bytes of that release's list of stored queries, in
    /// lower case hex.
    pub operations: String,
}

new!(Knows {
    release: String,
    operations: String
});

/// What a person is told where the industry refused a stored query it does
/// not know: the one text of it.
pub const UNKNOWN_QUERY: &str =
    "industry does not know a question of this release: update industry first";

new!(
    AppFacts {
        account: Account,
        grants: Vec<(String, String)>,
        on: Vec<Login>
    },
    here,
    container_words,
    knows
);

/// The form of the host's `/v2/app` answer: the protocol between the
/// host and the gateway of its upstream, two programs of two releases,
/// written down once here where both read it. The answer names its
/// project under `repository` as `owner/name`, and the host holds it to
/// its own: the answer of another repository is no answer. It carries
/// the App's bot account (login and id, both, as
/// tehas-app/tehas-factory#5533 has it), the permissions it holds with
/// their levels, and the installed fact under `state`, worded
/// `installed` or `not-installed` and no other way. A reader takes an
/// unknown field: a newer answer's extra words never spoil an older
/// reading. The levels are the contract's words `read`, `write` and
/// `admin`; a level nobody knows drops that one permission alone and
/// spoils nothing else. The strict reader of [`crate::json`] keeps a
/// name that came twice, which no whole answer of this form does.
/// A refusal of this route names itself in the `Tehas-Upstream-Error`
/// header, in the words of the constants below, and stands apart from
/// any failure of the way out. The spent refusal keeps its time: it
/// answers `429` with the one body `{"until":"YYYY-MM-DDTHH:MM:SSZ"}`,
/// the calendar time the budget is spent until. The not-served refusal
/// of a gateway that does not answer this route yet answers `503`, and
/// it is the industry beside the host that must be upgraded. The
/// levels under `grants` are those of this installation.
/// [`APP_ANSWER`] is the one sample both sides test against.
///
/// From industry 2.3 the answer names the release of the adapter the gateway
/// holds, under `adapter` as `release` and `operations`. The gateways that name it
/// are the ones that take the scope words `cycle-lend` and `cycle-issues` of
/// a factory: both came in 2.3, the words first, and no 2.2 gateway has
/// either. So the member is how a host learns, with no call tried, that the
/// words are known; without it they are taken as not known. Whether the
/// installation grants them it does not say.
pub const APP_ANSWER: &str = concat!(
    r#"{"repository":"acme/web","#,
    r#""account":{"id":"9001","login":"tehas-factory[bot]"},"#,
    r#""grants":{"contents":"write","issues":"write","metadata":"read","pull_requests":"write"},"#,
    r#""state":"installed"}"#
);

/// The word a refusal names: the site will not take the App's key.
pub const APP_REFUSAL_SIGNED_OUT: &str = "signin";
/// The word a refusal names: the budget is spent, and the answer keeps
/// its time under `until`.
pub const APP_REFUSAL_SPENT: &str = "spent";
/// The word a refusal names: the gateway does not answer this yet, and
/// the industry beside the host must be upgraded.
pub const APP_REFUSAL_NOT_YET: &str = "not-served";

/// Read the whole `/v2/app` answer to the App's facts, or to the one
/// outcome: any answer that is not the form's whole is `Unread`, never
/// empty and never installed nowhere. The answer of a repository that
/// is not `own` is no answer of ours, an account without its login or
/// id is no account, and `state` says installed or not installed, an
/// answer and not a refusal.
pub fn read_app(body: &[u8], own: &str) -> Got<AppFacts> {
    let unread = || crate::Outcome::Unread(crate::Unread::Inconsistent);
    let top = crate::json::read(body).ok_or_else(unread)?;
    let crate::json::Word::Object(entries) = &top else {
        return Err(unread());
    };
    whole(entries).ok_or_else(unread)?;
    let repository = text(entries, "repository").ok_or_else(unread)?;
    if !repository.eq_ignore_ascii_case(own) {
        return Err(unread());
    }
    let account = object(entries, "account").ok_or_else(unread)?;
    let login = text(account, "login").ok_or_else(unread)?;
    let id = text(account, "id").ok_or_else(unread)?;
    use crate::{AccountKind, Realm};
    let mut bot = Account::new(Realm::CodeHost, Login::new(login), AccountKind::Bot);
    bot.id = Some(crate::AccountId::new(id));
    let grants = object(entries, "grants").ok_or_else(unread)?;
    let mut held = Vec::with_capacity(grants.len());
    for (name, level) in grants {
        // Only the contract's words are levels; a word no one knows
        // leaves that permission unheld and spoils nothing.
        if let crate::json::Word::Text(level) = level {
            if matches!(level.as_str(), "read" | "write" | "admin") {
                held.push((name.clone(), level.clone()));
            }
        }
    }
    let mut facts = AppFacts::new(bot, held, Vec::new());
    facts.here = match text(entries, "state") {
        Some("installed") => true,
        Some("not-installed") => false,
        _ => return Err(unread()),
    };
    facts.knows = object(entries, "adapter").and_then(|a| {
        Some(Knows::new(
            text(a, "release")?.into(),
            text(a, "operations")?.into(),
        ))
    });
    facts.container_words = facts.knows.is_some();
    Ok(facts)
}

/// The time a spent refusal keeps, read whole with the same strictness
/// as the answer: the calendar text of `until`, or nothing else.
pub fn read_app_spent(body: &[u8]) -> Option<crate::At> {
    let top = crate::json::read(body)?;
    let crate::json::Word::Object(entries) = &top else {
        return None;
    };
    whole(entries)?;
    crate::events::rfc3339::read(text(entries, "until")?)
}

/// Whether every object of the answer names each field once: the strict
/// reader keeps a name that came twice for its reader to refuse, which
/// is here.
fn whole(entries: &[(String, crate::json::Word)]) -> Option<()> {
    let mut names: Vec<&str> = Vec::with_capacity(entries.len());
    for (name, value) in entries {
        if names.contains(&name.as_str()) {
            return None;
        }
        names.push(name);
        if let crate::json::Word::Object(inner) = value {
            whole(inner)?;
        }
    }
    Some(())
}

/// The named field of an answer, where it is an object.
fn object<'a>(
    entries: &'a [(String, crate::json::Word)],
    name: &str,
) -> Option<&'a [(String, crate::json::Word)]> {
    entries
        .iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| match v {
            crate::json::Word::Object(o) => Some(o.as_slice()),
            _ => None,
        })
}

/// The named field of an answer, where it is text the contract takes:
/// not empty, all visible ASCII, so no space, CR or LF ever crosses
/// from an answer into an account.
fn text<'a>(entries: &'a [(String, crate::json::Word)], name: &str) -> Option<&'a str> {
    let taken =
        |t: &'a str| (!t.is_empty() && t.bytes().all(|b| (0x21..=0x7e).contains(&b))).then_some(t);
    entries
        .iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| match v {
            crate::json::Word::Text(t) => taken(t),
            _ => None,
        })
}

/// A token of the App, with the project it was minted for and the scope
/// it was minted under.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Minted {
    /// The token.
    pub token: Token,
    /// The scope it was minted for, alone.
    pub scope: Scope,
    /// The project it is good for, alone.
    pub project: ProjectName,
    /// The project's own id, the one the code host's facts give.
    pub id: ProjectId,
}

new!(Minted {
    token: Token,
    scope: Scope,
    project: ProjectName,
    id: ProjectId
});

/// A person and their token, for the caller's keyring.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SignedIn {
    /// The person's account.
    pub account: Account,
    /// Their token, with its end.
    pub token: Token,
}

new!(SignedIn {
    account: Account,
    token: Token
});

/// The long-lived credentials of a new App, given once. No secret of it
/// prints and none is ever serialized.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AppMade {
    /// The App, as the site names it.
    pub app: String,
    /// Its account's login.
    pub login: Login,
    /// The key that signs its assertions.
    pub key: Secret,
    /// Its client, where the site gave one.
    pub client: Option<Client>,
}

new!(
    AppMade {
        app: String,
        login: Login,
        key: Secret
    },
    client
);

/// The App's client: its id in the clear and its secret.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Client {
    /// The client's id.
    pub id: String,
    /// The client's secret.
    pub secret: Secret,
}

new!(Client {
    id: String,
    secret: Secret
});

/// One project's credential calls. Every call is one connection and one
/// instance; nothing is kept between two.
pub trait Credentials: Reports + Send {
    /// What the site says of the App. `NotFound`: the site does not
    /// know it, as just after it was made. `SignedOut`: it does not
    /// take the key it signs with, or this machine's clock is off.
    fn app(&mut self) -> Got<AppFacts>;
    /// Whether `name` names a group and not a person. `NotFound`: the
    /// site knows no such account. Asks no credential.
    fn is_group(&mut self, name: &Login) -> Got<bool>;
    /// A token of the App for this project alone and `scope` alone.
    /// `NotFound`: the App is not installed here. `Forbidden`: it may
    /// not do what the scope needs. Only a `Scope::Full` token may
    /// lack a permission the caller's need does not name; every other
    /// scope is whole or refused.
    fn mint(&mut self, scope: Scope) -> Got<Minted>;
    /// The person behind a finished sign-in, and their token, for the
    /// caller's keyring. `back` is where the person goes after the
    /// exchange. `Forbidden`: the code was never taken.
    /// `Unavailable` with `sent` of `Maybe`: the code may have been
    /// spent.
    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn>;
    /// The long-lived credentials of a new App, for the setup code that
    /// made it. The code works once: asked again, or for a code that
    /// was never taken, the call is `Forbidden`.
    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade>;
}

/// What holds the App's long-lived credentials: its signing key and its
/// client secret. A caller asks it only while a credential call this
/// caller opened is in flight. Named `Holder` by no one: the ledger's
/// `Holder` holds who pays, not what signs.
pub trait CredentialHolder: Send + Sync {
    /// The App's assertion, signed now, with its end. It takes nothing,
    /// so it signs nothing but itself. `None` where the holder has no
    /// key: the call that would sign goes unsent.
    fn assertion(&self) -> Option<Token>;
    /// The App's client, where it has one.
    fn client(&self) -> Option<Client>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_answer_of_the_credential_port_prints_a_secret() {
        let made = AppMade::new("app".to_string(), Login::new("app"), Secret::new("hunter2"));
        assert!(!format!("{made:?}").contains("hunter2"));
        let mut with_client =
            AppMade::new("app".to_string(), Login::new("app"), Secret::new("hunter2"));
        with_client.client = Some(Client::new("client".to_string(), Secret::new("hunter2")));
        assert!(!format!("{with_client:?}").contains("hunter2"));
        let minted = Minted::new(
            Token::new(Secret::new("hunter2"), crate::At::new(1)),
            Scope::Read,
            ProjectName::new("p/w"),
            ProjectId::new("1"),
        );
        assert!(!format!("{minted:?}").contains("hunter2"));
    }

    #[test]
    fn a_new_answer_leaves_its_rest_empty_false_or_none() {
        let facts = AppFacts::new(
            Account::new(
                crate::Realm::CodeHost,
                Login::new("app"),
                crate::AccountKind::Bot,
            ),
            Vec::new(),
            Vec::new(),
        );
        assert!(!facts.here);
        assert!(made_none().is_none());
    }

    fn made_none() -> Option<Client> {
        AppMade::new("a".to_string(), Login::new("a"), Secret::new("k")).client
    }

    // The form of the `/v2/app` answer (tehas-app/tehas-industry#3100):
    // its laws at the ports, on the one sample both sides test against.

    /// The project the sample names and the laws hold their reader to.
    const OWN: &str = "acme/web";

    fn read(text: &str) -> crate::Got<AppFacts> {
        read_app(text.as_bytes(), OWN)
    }

    fn sample_with(from: &str, to: &str) -> String {
        APP_ANSWER.replacen(from, to, 1)
    }

    fn unread(got: crate::Got<AppFacts>, what: &str) {
        assert_eq!(
            got.err(),
            Some(crate::Outcome::Unread(crate::Unread::Inconsistent)),
            "{what} reads as no answer"
        );
    }

    #[test]
    fn the_answer_is_held_to_its_own_project() {
        assert!(
            read(&sample_with(r#""acme/web""#, r#""ACME/WEB""#)).is_ok(),
            "case is not difference, as the mint holds its project"
        );
    }

    #[test]
    fn not_installed_is_an_answer_of_its_own_word() {
        // Not installed is the answer of its own word, never a refusal.
        let facts = read(&sample_with(r#""installed""#, r#""not-installed""#))
            .expect("not installed is an answer, not a refusal");
        assert!(!facts.here);
        assert_eq!(facts.account.login.as_str(), "tehas-factory[bot]");
    }

    #[test]
    fn the_levels_are_read_write_and_admin() {
        for level in ["read", "write", "admin"] {
            let body = sample_with(r#""metadata":"read""#, &format!(r#""metadata":"{level}""#));
            assert_eq!(read(&body).expect("a contract word").grants[2].1, level);
        }
        // A level nobody knows drops that permission alone: the App
        // holds it not, and the rest of the answer stands whole.
        let body = sample_with(
            r#""metadata":"read""#,
            r#""metadata":"supreme","secrets":"nonsense""#,
        );
        let facts = read(&body).expect("an unknown level spoils no answer");
        let held: Vec<&str> = facts.grants.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            held,
            ["contents", "issues", "pull_requests"],
            "the unknown ones are not held"
        );
    }

    const LOGIN: &str = r#""login":"tehas-factory[bot]""#;
    const ACCOUNT: &str = r#""account":{"id":"9001","login":"tehas-factory[bot]"}"#;
    const ACCOUNT_ROW: &str = r#""account":{"id":"9001","login":"tehas-factory[bot]"},"#;
    const GRANTS_ROW: &str = concat!(
        r#""grants":{"contents":"write","issues":"write","#,
        r#""metadata":"read","pull_requests":"write"},"#,
    );

    /// Every body the form refuses, in one table: none of them is an
    /// answer, and none of them is a refusal of another kind either.
    #[test]
    fn the_refused_bodies_are_no_answer() {
        let refused: [(&str, &str, &str); 16] = [
            ("no repository", r#""repository":"acme/web","#, ""),
            (
                "an empty repository",
                r#""repository":"acme/web""#,
                r#""repository":"""#,
            ),
            (
                "the answer of another repository",
                r#""acme/web""#,
                r#""acme/other""#,
            ),
            ("the account without its id", r#""id":"9001","#, ""),
            ("an empty id", r#""id":"9001""#, r#""id":"""#),
            (
                "an id of a number, which is no id",
                r#""id":"9001""#,
                r#""id":9001"#,
            ),
            ("the account without its name", LOGIN, r#""kind":"bot""#),
            ("an empty name", LOGIN, r#""login":"""#),
            (
                "a state of no contract word",
                r#""state":"installed""#,
                r#""state":"yes""#,
            ),
            ("no state at all", r#","state":"installed""#, ""),
            ("no account", ACCOUNT_ROW, ""),
            ("no grants at all", GRANTS_ROW, ""),
            (
                "an account that is no object",
                ACCOUNT,
                r#""account":"bot""#,
            ),
            (
                "a state twice",
                r#"{"repository""#,
                r#"{"state":"installed","repository""#,
            ),
            (
                "a login twice",
                LOGIN,
                r#""login":"other","login":"tehas-factory[bot]""#,
            ),
            (
                "a permission twice",
                r#""issues":"write""#,
                r#""issues":"read","issues":"write""#,
            ),
        ];
        for (what, from, to) in refused {
            unread(read(&sample_with(from, to)), what);
        }
        unread(read("[]"), "an answer that is no object");
        unread(read("not json"), "bytes that do not read");
    }

    /// The member a 2.3 gateway adds is the sign that it knows a container's
    /// words: both its names, each a text. Anything else of that name spoils
    /// no answer and tells nothing.
    #[test]
    fn the_gateways_adapter_tells_that_it_knows_a_containers_words() {
        let with = |member: &str| {
            let text = sample_with("{", &format!("{{{member},"));
            read(&text).expect("the answer reads").container_words
        };
        assert!(!read(APP_ANSWER).expect("the sample reads").container_words);
        assert!(with(
            r#""adapter":{"release":"v2.1.0","operations":"ab12"}"#
        ));
        let whole = sample_with(
            "{",
            r#"{"adapter":{"release":"v2.1.0","operations":"ab12"},"#,
        );
        assert_eq!(
            read(&whole).expect("the answer reads").knows,
            Some(Knows::new("v2.1.0".into(), "ab12".into()))
        );
        assert_eq!(read(APP_ANSWER).expect("the sample reads").knows, None);
        for other in [
            r#""adapter":{}"#,
            r#""adapter":"v2.1.0""#,
            r#""adapter":{"release":"v2.1.0"}"#,
            r#""adapter":{"operations":"ab12"}"#,
            r#""adapter":{"release":"","operations":"ab12"}"#,
            r#""adapter":{"release":3,"operations":"ab12"}"#,
            r#""adapters":{"release":"v2.1.0","operations":"ab12"}"#,
        ] {
            assert!(!with(other), "{other}");
        }
    }

    #[test]
    fn the_spent_refusal_keeps_its_time() {
        let until = 1_800_000_000_i64;
        let text = crate::events::rfc3339::text(crate::At::new(until)).expect("calendar text");
        let keep = |body: &str| read_app_spent(body.as_bytes()).map(|a| a.secs());
        let twice = r#"{"until":"2027-01-01T00:00:00Z","until":"2028-01-01T00:00:00Z"}"#;
        assert_eq!(
            keep(&format!(r#"{{"until":"{text}"}}"#)),
            Some(until),
            "the refusal keeps its time"
        );
        assert_eq!(keep(r#"{"until":9001}"#), None, "a number is no time");
        assert_eq!(
            keep(r#"{"until":"nope"}"#),
            None,
            "a word no calendar reads is no time"
        );
        assert_eq!(keep("{}"), None, "a refusal that names no time");
        assert_eq!(keep(twice), None, "until twice is no time");
    }
}
