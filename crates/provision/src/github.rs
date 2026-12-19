//! GitHub as industry asks it from the laptop and from the gateway road:
//! the token `gh` is signed in with here, read by nothing else; and the
//! three credential calls of the road, `app`, `is_group` and `mint`, on
//! the vendored port whose answerer on a host is the adapter host of the
//! release the pin names. The command site, the App and the reach of the
//! direct reads are cut with the built-in client and return as a child
//! host (I-P17b).

use std::time::Duration;

use tehas_ports::{AppFacts, Login, Minted, Outcome, Scope};

use crate::create::Runner;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// How long one pass of a host command may take: a release's download,
/// the longest, had fifteen minutes in 1.x.
pub const PASS: Duration = Duration::from_secs(15 * 60);

/// How long `gh auth token` may take to say this machine's token.
const AMBIENT_BOUND: Duration = Duration::from_secs(20);

/// The token `gh` is signed in with on this machine, for a program run as
/// the operator: it travels in a request's header like any other, never on
/// a command line. None when `gh` has no sign-in, so the reads go as a
/// stranger's, which a public repository answers.
pub fn ambient_token<R: Runner + ?Sized>(r: &R) -> Option<String> {
    let args = ["auth".to_owned(), "token".to_owned()];
    let out = r.ask_within("gh", &args, AMBIENT_BOUND).ok()?;
    if !out.ok() {
        return None;
    }
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!token.is_empty()).then_some(token)
}

/// The kit word that says the factory's tehas loads the fifth line of
/// the adapter upstream's block beside its four; the login is the App's,
/// and the App's facts answer it here.
pub(crate) const LOGIN_WORD: &str = "adapter-upstream-login";

/// The permissions the gateway road needs of the App, each with its
/// level. The road refuses by name, before anything is made, when the
/// App's answer lacks one.
pub const ROAD_GRANTS: [(&str, &str); 3] = [
    ("contents", "write"),
    ("issues", "write"),
    ("pull_requests", "write"),
];

/// The scope the road's proof mints: the read of the moment, nothing
/// wider. A token that cannot be minted says the App may not act on the
/// project, and the command stops before it makes anything.
pub const ROAD_SCOPE: Scope = Scope::Read;

/// The operator's words for a refused credential call, from the kind of
/// the answer alone, never text of the site: down and spent take the
/// command's failure (exit 1), never the settings' 78.
pub(crate) fn road_words(what: &str, o: &Outcome) -> String {
    let why = match o {
        Outcome::Spent { until, .. } => {
            return format!(
                "{what}: the site's budget for this machine is spent until {}; nothing was touched, and ask again when it answers",
                until.secs()
            );
        }
        Outcome::Unavailable { .. } => "the site is down or does not answer in time",
        Outcome::SignedOut => {
            "the site will not take the App's assertion, or this machine's clock is off"
        }
        Outcome::Forbidden => "the App may not do what this road needs of it",
        Outcome::NotFound => "the site does not know it",
        Outcome::Unread(_) => "the site's answer could not be read whole",
        _ => "the site refused the call",
    };
    format!("{what}: {why}; nothing was touched")
}

/// The facts of the App the road acts as, through the runner's port; the
/// pinned host signs from its own holder, so no program of provision
/// opens the App key. Err names the kind of the refusal.
pub fn app_facts<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<AppFacts, String> {
    let mut port = r.credentials(repo)?;
    port.app()
        .map_err(|o| road_words(&format!("the App of the gateway road on {repo}"), &o))
}

/// Whether `name` names a group and not a person. The call asks no
/// credential: the answer is the site's, and no key goes with it.
pub fn is_group<R: Runner + ?Sized>(r: &R, repo: &str, name: &str) -> Result<bool, String> {
    let mut port = r.credentials(repo)?;
    port.is_group(&Login::new(name))
        .map_err(|o| road_words(&format!("whether the labeler {name} names a group"), &o))
}

/// A token of the App for `repo` alone, under `scope` alone. The answer
/// carries the project's own id; provision records it nowhere.
pub fn mint_of<R: Runner + ?Sized>(r: &R, repo: &str, scope: Scope) -> Result<Minted, String> {
    let mut port = r.credentials(repo)?;
    port.mint(scope)
        .map_err(|o| road_words(&format!("a token of the App for {repo}"), &o))
}

/// The road's three calls, asked before the first write anywhere and
/// before any drain: the labelers' names, for that call asks no
/// credential; the App's facts; one token as the proof. Ok: the App's
/// login, the fifth line. Err says why nothing was made.
pub fn road_gate<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    labellers: &[String],
) -> Result<String, String> {
    for name in labellers {
        if !is_group(r, repo, name)? {
            return Err(format!(
                "{repo}: the labeler {name} names a person, not a group: name the group whose labels the factory reads"
            ));
        }
    }
    let facts = app_facts(r, repo)?;
    let login = facts.account.login.as_str();
    if !facts.here {
        let slug = login.strip_suffix("[bot]").unwrap_or(login);
        return Err(format!(
            "the App {login} is not installed on {repo}: install it at https://github.com/settings/apps/{slug}/installations, then run the command again"
        ));
    }
    let need = ROAD_GRANTS
        .iter()
        .map(|(perm, level)| format!("{perm} ({level})"))
        .collect::<Vec<_>>()
        .join(", ");
    let lacked: Vec<String> = ROAD_GRANTS
        .iter()
        .filter(|(need, level)| {
            !facts
                .grants
                .iter()
                .any(|(grant, at)| grant == need && at == level)
        })
        .map(|(perm, level)| format!("{perm} ({level})"))
        .collect();
    if !lacked.is_empty() {
        return Err(format!(
            "the App {login} lacks {} of {repo}: the road needs {}; nothing was made",
            lacked.join(", "),
            need
        ));
    }
    // One token of the read scope, used for nothing and gone with this
    // answer: where it cannot be minted the App may not act here.
    mint_of(r, repo, ROAD_SCOPE)?;
    Ok(login.to_owned())
}
