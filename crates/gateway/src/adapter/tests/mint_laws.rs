//! The laws of the credentials the gateway mints (#1773 part c, and the
//! versions of the listener): the `adapter` class of both versions,
//! `/v1/mint/cycle`, `/v2/mint/<scope>` and the sign-in exchange, against
//! a fake that answers as GitHub's API and as the supplier at one loopback
//! address over the test CA. A request that carries the App's JSON web
//! token is GitHub's look up (a `GET`) or its mint (a `POST`), the
//! exchanged person's `GET /user` is the version 2 answer's, and any other
//! is a forwarded one. The repository paths are the adapter's own naming
//! ([`installation_path`]); the requests the `adapter` class may make stand
//! in the reach rows of [`REACH`], which the fence of the forwarded
//! classes reads.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::adapter::app::{App, installation_path};
use serde_json::json;

use super::*;
use settings::view::LISTENER_NAME;

/// The API host of the laws: one of the test certificate's names, and
/// listed with the credential, so `adapter` reaches it.
pub(super) const API: &str = "supplier.test";
/// A host listed with the credential that is not GitHub's API.
const ELSEWHERE: &str = "other.supplier.test";
/// What the fake's installation grants: what a mint may ask, and no more.
const GRANTED: [(&str, &str); 10] = [
    ("actions", "read"),
    ("checks", "write"),
    ("contents", "write"),
    ("issues", "read"),
    ("issues", "write"),
    ("members", "read"),
    ("metadata", "read"),
    ("organization_administration", "write"),
    ("pull_requests", "write"),
    ("statuses", "read"),
];
/// The expiry of every token the fake mints, but a short one's.
const EXPIRES: &str = "2999-01-01T00:00:00Z";
/// The words of every token the fake mints, before its number.
pub(super) const MINTED: &str = "minted-token-";
/// The GitHub id the fake gives each repository of a mint's answer, the
/// number GitHub puts in `repositories` beside `name` and `full_name`.
const REPOSITORY_ID: u64 = 123_456_789;
/// The settings repository of the listeners planned from the shipped entry.
pub(super) const SETTINGS_REPO: &str = "beta/web";
/// The slug of the fake's published App.
pub(super) const SLUG: &str = "tehas-factory";
/// The bot id of the fake's published App.
pub(super) const BOT_ID: u64 = 9001;

/// How the fake answers a mint.
#[derive(Clone, Copy)]
pub(super) enum Goes {
    /// A token, when the body asks no more than [`GRANTED`]; else 422.
    Minted,
    /// A token that expires in five minutes.
    Short,
    /// A token GitHub says reaches more than was asked.
    Wider,
    /// This status, with GitHub's message.
    Status(u16),
    /// A token, after longer than any deadline of the laws.
    Hang,
    /// A token whose answer names no repositories.
    Unlisted,
    /// A token whose answer says it reaches every repository of the
    /// installation.
    Every,
    /// A token, in an answer of a content coding other than identity.
    Gzip,
    /// The installation's look up answered in a content coding other than
    /// identity.
    LookupGzip,
    /// A token whose answer lists its repositories twice.
    Two,
    /// A token whose one repository names no `id`.
    NoId,
    /// A token whose one repository names no `full_name`.
    NoFullName,
    /// A token whose one repository's `full_name` names another owner.
    OtherOwner,
    /// The person's `GET /user` answered with nothing: the version 2
    /// answer names no account.
    NoUser,
    /// A mint that answers after six seconds, to keep a place held.
    Slow,
    /// The three look ups answer as the contract's one sample: the App's
    /// own record with its slug, the bot account of type `Bot`, and an
    /// installed installation granting the sample's four permissions
    /// with its `suspended_at` null.
    Sample,
    /// The App's own look up answers this status instead.
    AppStatus(u16),
    /// The installation's look up answers this status instead.
    InstallStatus(u16),
    /// The App's own look up answers this status with the rate headers
    /// the bits name: bit 1 `x-ratelimit-reset` ten minutes ahead, bit 2
    /// `Retry-After` of thirty seconds, bit 4 `x-ratelimit-remaining` at
    /// zero, bit 8 `x-ratelimit-remaining` at forty.
    AppSpent(u16, u8),
    /// The installation's look up answers as [`Goes::AppSpent`] does.
    InstallSpent(u16, u8),
    /// The bot's user ask answers as [`Goes::AppSpent`] does.
    BotSpent(u16, u8),
    /// The bot's user ask answers this status with no rate headers, as
    /// [`Goes::AppStatus`] does.
    BotStatus(u16),
    /// The App stands uninstalled: the installation's look up answers 404.
    Missing,
    /// The installation's `suspended_at` is this date-time, and the
    /// field is missing when None.
    Suspension(Option<&'static str>),
    /// Both answers hold one field no reader knows: it is taken, never
    /// refused, and never reaches the answer.
    UnknownField,
    /// The installation grants one permission at a level no one knows.
    UnknownLevel,
    /// The installation holds more than the four of the contract, one of
    /// them at a level no reader knows: the answer hands on every
    /// permission of a level GitHub names, and none of the other.
    Wide,
    /// The bot's user answer names no id.
    NoBotId,
    /// The bot's user answer gives this account type, never `Bot`.
    BotType(&'static str),
    /// The App's own answer names no slug.
    NoSlug,
    /// The installation grants these alone, in place of [`GRANTED`].
    Grants(&'static [(&'static str, &'static str)]),
}

impl Goes {
    /// What the fake's installation grants.
    fn granted(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Goes::Grants(these) => these,
            _ => &GRANTED,
        }
    }
}

/// The test App: the one test key testing keeps for the whole tree.
pub(super) fn app() -> App {
    let pem = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../testing/fixtures/test-app-key.pem"),
    )
    .unwrap();
    App { id: 4242, pem }
}

/// Whether the fake saw the App's own JSON web token on `g`: GitHub's
/// look up or mint, never a forwarded request.
pub(super) fn as_app(g: &Got) -> bool {
    g.header("authorization")
        .is_some_and(|a| a.starts_with(b"Bearer eyJ"))
}

fn is_mint(g: &Got) -> bool {
    as_app(g) && g.method == "POST"
}

fn is_lookup(g: &Got) -> bool {
    as_app(g) && g.method == "GET"
}

/// The installation of each repository: acme/web and the two beside it 77,
/// beta/web 88; any other is not installed.
fn fake_installation(target: &str) -> Option<u64> {
    let of_acme = [
        "acme/web",
        "acme/shop",
        "acme/depot",
        "acme/backlog",
        "acme/parts",
    ];
    if of_acme
        .iter()
        .any(|repo| target == installation_path(repo).unwrap())
    {
        Some(77)
    } else if target == installation_path("beta/web").unwrap() {
        Some(88)
    } else {
        None
    }
}

fn json_headers(id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("content-type", "application/json".into()),
        ("x-github-request-id", id.into()),
    ]
}

/// The App's own path as the gateway names it: the fake dials what the
/// listener asks, from the one place the path lives.
pub(super) fn app_target() -> String {
    crate::adapter::app::app_path()
}

/// The bot account's path as the gateway names it: the fake dials what
/// the listener asks, from the one place the path lives.
pub(super) fn bot_target() -> String {
    crate::adapter::app::bot_path(SLUG)
}

/// The App's own record as GitHub's published description draws an app:
/// every required field of the app object, with the one `goes` leaves
/// out and the one it adds.
fn app_record(goes: Goes) -> String {
    let mut parts: Vec<String> = vec![
        "\"id\":4242".into(),
        "\"node_id\":\"I_kgDOAtF4c7\"".into(),
        "\"owner\":{\"id\":4241,\"login\":\"{SLUG}\",\"type\":\"Organization\"}".into(),
        "\"name\":\"Tehas Factory\"".into(),
        "\"description\":\"the factory's App\"".into(),
        "\"external_url\":\"https://ghe.test/tehas-factory\"".into(),
        "\"html_url\":\"https://ghe.test/apps/tehas-factory\"".into(),
        "\"created_at\":\"2026-01-01T00:00:00Z\"".into(),
        "\"updated_at\":\"2026-01-01T00:00:00Z\"".into(),
        "\"permissions\":{\"contents\":\"write\",\"issues\":\"write\"}".into(),
        "\"events\":[\"push\"]".into(),
    ];
    if !matches!(goes, Goes::NoSlug) {
        parts.push(format!("\"slug\":\"{SLUG}\""));
    }
    if let Goes::UnknownField = goes {
        parts.push("\"future\":\"pro\"".into());
    }
    format!("{{{}}}", parts.join(","))
}

/// A GitHub user as the published description draws one: every required
/// field, of the account type `kind`. The fake's answer to the bot ask
/// and the `account` of every installation answer are made of it.
fn user_body(login: &str, kind: &str) -> String {
    format!(
        "{{\"login\":\"{login}\",\"id\":{BOT_ID},\"node_id\":\"MDQ6VXNlcjkwMDE=\",\
         \"avatar_url\":\"https://ghe.test/u/{login}\",\"gravatar_id\":\"\",\
         \"url\":\"https://ghe.test/users/{login}\",\"html_url\":\"https://ghe.test/{login}\",\
         \"followers_url\":\"https://ghe.test/f\",\"following_url\":\"https://ghe.test/g\",\
         \"gists_url\":\"https://ghe.test/h\",\"starred_url\":\"https://ghe.test/i\",\
         \"subscriptions_url\":\"https://ghe.test/j\",\"organizations_url\":\"https://ghe.test/k\",\
         \"repos_url\":\"https://ghe.test/l\",\"events_url\":\"https://ghe.test/m\",\
         \"received_events_url\":\"https://ghe.test/n\",\"type\":\"{kind}\",\"site_admin\":false,\
         \"name\":\"{login}\",\"company\":null,\"blog\":\"\",\"location\":null,\"email\":null,\
         \"hireable\":null,\"bio\":null,\"public_repos\":0,\"public_gists\":0,\"followers\":0,\
         \"following\":0,\"created_at\":\"2026-01-01T00:00:00Z\",\"updated_at\":\"2026-01-01T00:00:00Z\",\
         \"private_gists\":0,\"total_private_repos\":0,\"owned_private_repos\":0,\"disk_usage\":0,\
         \"collaborators\":0,\"two_factor_authentication\":false,\
         \"plan\":{{\"collaborators\":0,\"name\":\"free\",\"space\":0,\"private_repos\":0}}}}"
    )
}

/// An installation as the published description draws one: every
/// required field, with these `permissions` and this `suspended_at`,
/// both written as GitHub writes them (None leaves the field out). No
/// reader of the gateway reads more than it needs of the two.
fn installation_body(id: u64, permissions: &str, suspended_at: Option<&str>) -> String {
    let account = user_body("acme", "Organization");
    // The mint's place is written in the clear, counted by the minting
    // laws' own check: the fake answers the published shape and drives
    // nothing along GitHub's own path.
    let suspension = suspended_at.map_or_else(String::new, |at| format!(",\"suspended_at\":{at}"));
    format!(
        "{{\"id\":{id},\"account\":{account},\"repository_selection\":\"all\",\
         \"access_tokens_url\":\"https://ghe.test/a/{id}/access_tokens\",\
         \"repositories_url\":\"https://ghe.test/r/{id}\",\"html_url\":\"https://ghe.test/v/{id}\",\
         \"app_id\":4242,\"target_id\":4241,\"target_type\":\"Organization\",\
         \"permissions\":{permissions},\"events\":[\"push\"],\
         \"created_at\":\"2026-01-01T00:00:00Z\",\"updated_at\":\"2026-01-01T00:00:00Z\",\
         \"single_file_name\":null,\"app_slug\":\"{SLUG}\",\"suspended_by\":null{suspension}}}"
    )
}

/// The installation of the row's repository as the contract's sample
/// draws it: the four grants, unsuspended unless `goes` says another
/// date, with `metadata` at a level no reader knows when `goes` is
/// [`Goes::UnknownLevel`] or [`Goes::Wide`], and the wide holding on.
fn sample_installation(id: u64, goes: Goes) -> String {
    let metadata = match goes {
        Goes::UnknownLevel | Goes::Wide => "pro",
        _ => "read",
    };
    let mut permissions = format!(
        "{{\"contents\":\"write\",\"issues\":\"write\",\"metadata\":\"{metadata}\",\
         \"pull_requests\":\"write\"}}"
    );
    if let Goes::Wide = goes {
        permissions = permissions.replace(
            "}",
            ",\"actions\":\"read\",\"checks\":\"admin\",\"statuses\":\"none\"}",
        );
    }
    let suspended = match goes {
        Goes::Suspension(None) => None,
        Goes::Suspension(Some(at)) => Some(format!("\"{at}\"")),
        _ => Some("null".to_owned()),
    };
    let mut body = installation_body(id, &permissions, suspended.as_deref());
    if let Goes::UnknownField = goes {
        body.insert_str(body.len() - 1, ",\"plan\":\"free\"");
    }
    body
}

/// A refused answer of `status` with the rate headers the bits of `h`
/// name: bit 1 `x-ratelimit-reset` ten minutes ahead, bit 2
/// `Retry-After` of thirty seconds, bit 4 `x-ratelimit-remaining` at
/// zero, bit 8 `x-ratelimit-remaining` at forty.
fn spent_answer(
    status: u16,
    h: u8,
    id: &str,
    now: Duration,
) -> (u16, Vec<(&'static str, String)>, Vec<u8>, Duration) {
    let mut headers = json_headers(id);
    if h & 1 != 0 {
        headers.push((
            "x-ratelimit-reset",
            (Utc::now().timestamp() + 600).to_string(),
        ));
    }
    if h & 2 != 0 {
        headers.push(("retry-after", "30".into()));
    }
    if h & 4 != 0 {
        headers.push(("x-ratelimit-remaining", "0".into()));
    }
    if h & 8 != 0 {
        headers.push(("x-ratelimit-remaining", "40".into()));
    }
    let body = json!({"message": "refused"}).to_string().into_bytes();
    (status, headers, body, now)
}

/// The fake: GitHub's installation look up and mint as `goes` says, and
/// the supplier's `200` for anything else.
pub(super) fn github(goes: Goes) -> Script {
    let minted = Arc::new(AtomicUsize::new(0));
    Script::Route(Arc::new(move |got: &Got| {
        let now = Duration::ZERO;
        if is_lookup(got) && got.target == app_target() {
            if let Goes::AppStatus(s) = goes {
                let body = json!({"message": "refused"}).to_string().into_bytes();
                return (s, json_headers("APP:refused"), body, now);
            }
            if let Goes::AppSpent(s, h) = goes {
                return spent_answer(s, h, "APP:refused", now);
            }
            let body = app_record(goes);
            return (200, json_headers("APP:1"), body.into_bytes(), now);
        }
        if is_lookup(got) {
            if let Goes::InstallStatus(s) = goes {
                let body = json!({"message": "refused"}).to_string().into_bytes();
                return (s, json_headers("LOOKUP:refused"), body, now);
            }
            if let Goes::InstallSpent(s, h) = goes {
                return spent_answer(s, h, "LOOKUP:refused", now);
            }
            let Some(id) = fake_installation(&got.target) else {
                return (404, json_headers("LOOKUP:404"), b"{}".to_vec(), now);
            };
            if let Goes::Missing = goes {
                return (404, json_headers("LOOKUP:404"), b"{}".to_vec(), now);
            }
            let sample = matches!(
                goes,
                Goes::Sample
                    | Goes::UnknownField
                    | Goes::UnknownLevel
                    | Goes::Wide
                    | Goes::Suspension(_)
                    | Goes::NoSlug
            );
            let body = if sample {
                sample_installation(id, goes)
            } else {
                let granted: serde_json::Map<String, serde_json::Value> = goes
                    .granted()
                    .iter()
                    .map(|(n, l)| ((*n).to_owned(), json!(l)))
                    .collect();
                installation_body(id, &json!(granted).to_string(), Some("null"))
            };
            let mut headers = json_headers("LOOKUP:1");
            if let Goes::LookupGzip = goes {
                headers.push(("content-encoding", "gzip".into()));
            }
            return (200, headers, body.into_bytes(), now);
        }
        if is_mint(got) {
            let id = if got.target.contains("/77/") { 77 } else { 88 };
            // The repository's owner is the installation's: acme/web 77,
            // beta/web 88, as [`fake_installation`] pairs them.
            let owner = if id == 77 { "acme" } else { "beta" };
            let asked: serde_json::Value = serde_json::from_slice(&got.body).unwrap();
            let within = asked["permissions"].as_object().is_some_and(|p| {
                p.iter().all(|(name, level)| {
                    goes.granted().iter().any(|(n, l)| {
                        n == name && (level == *l || (level == "read" && *l == "write"))
                    })
                })
            });
            let delay = match goes {
                Goes::Status(s) => {
                    let body = json!({"message": "refused"}).to_string().into_bytes();
                    return (s, json_headers("MINT:refused"), body, now);
                }
                Goes::Hang => Duration::from_secs(30),
                Goes::Slow => Duration::from_secs(6),
                _ => now,
            };
            if !within {
                let body = json!({"message": "The permissions requested are not granted"});
                return (
                    422,
                    json_headers("MINT:422"),
                    body.to_string().into_bytes(),
                    now,
                );
            }
            let n = minted.fetch_add(1, Ordering::SeqCst) + 1;
            let expires = match goes {
                Goes::Short => (Utc::now() + chrono::Duration::minutes(5))
                    .to_rfc3339_opts(SecondsFormat::Secs, true),
                _ => EXPIRES.to_owned(),
            };
            let mut permissions = asked["permissions"].clone();
            permissions["metadata"] = json!("read");
            if let Goes::Wider = goes {
                permissions["administration"] = json!("write");
            }
            // GitHub answers each repository of the mint as a whole
            // object, not the bare name it was asked with: its id, its
            // name, its full name of owner and name, and whether it is
            // private.
            let repositories: Vec<serde_json::Value> = asked["repositories"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|name| {
                    let name = name.as_str().unwrap();
                    json!({
                        "id": REPOSITORY_ID,
                        "name": name,
                        "full_name": format!("{owner}/{name}"),
                        "private": true,
                    })
                })
                .collect();
            let mut body = json!({
                "token": format!("{MINTED}{n}"),
                "expires_at": expires,
                "permissions": permissions,
                "repository_selection": "selected",
                "repositories": repositories,
                "installation": id,
            });
            match goes {
                Goes::Unlisted => {
                    body.as_object_mut().unwrap().remove("repositories");
                }
                Goes::Every => body["repository_selection"] = json!("all"),
                Goes::Two => {
                    let repos = body["repositories"].as_array_mut().unwrap();
                    let second = repos.first().cloned().unwrap();
                    repos.push(second);
                }
                Goes::NoId => {
                    let only = body["repositories"][0].as_object_mut().unwrap();
                    only.remove("id");
                }
                Goes::NoFullName => {
                    let only = body["repositories"][0].as_object_mut().unwrap();
                    only.remove("full_name");
                }
                Goes::OtherOwner => {
                    let only = body["repositories"][0].as_object_mut().unwrap();
                    let name = only["name"].as_str().unwrap().to_owned();
                    only["full_name"] = json!(format!("other/{name}"));
                }
                _ => {}
            }
            let mut headers = json_headers(&format!("MINT:{n}"));
            if let Goes::Gzip = goes {
                headers.push(("content-encoding", "gzip".into()));
            }
            return (201, headers, body.to_string().into_bytes(), delay);
        }
        if got.method == "GET" && got.target == bot_target() {
            if let Goes::BotSpent(s, h) = goes {
                return spent_answer(s, h, "BOT:refused", now);
            }
            if let Goes::BotStatus(s) = goes {
                let body = json!({"message": "refused"}).to_string().into_bytes();
                return (s, json_headers("BOT:refused"), body, now);
            }
            if got.header("authorization").is_some() {
                // The bot account is asked without any credential: one
                // that comes signed is refused like the site's budget
                // would be.
                return (401, json_headers("BOT:signed"), b"{}".to_vec(), now);
            }
            let kind = match goes {
                Goes::BotType(w) => w,
                _ => "Bot",
            };
            let mut body = user_body(&format!("{SLUG}[bot]"), kind);
            if let Goes::NoBotId = goes {
                body = body.replacen(&format!("\"id\":{BOT_ID},"), "", 1);
            }
            return (200, json_headers("BOT:1"), body.into_bytes(), now);
        }
        if got.method == "GET" && got.target == user_path() {
            if let Goes::NoUser = goes {
                return (404, json_headers("USER:404"), b"{}".to_vec(), now);
            }
            let body = json!({"id": 7, "login": "acme-dev", "type": "User"});
            return (
                200,
                json_headers("USER:1"),
                body.to_string().into_bytes(),
                now,
            );
        }
        (
            200,
            vec![
                ("content-type", "application/json".into()),
                ("x-github-request-id", "ABCD:1234:5678".into()),
                ("set-cookie", "s=1".into()),
                ("www-authenticate", "Basic".into()),
            ],
            b"{\"items\":[1,2]}".to_vec(),
            now,
        )
    }))
}

/// The requests the fake saw that were forwarded, not GitHub's mint or
/// look up.
pub(super) fn forwarded(sup: &Fake) -> Vec<Got> {
    sup.got
        .lock()
        .unwrap()
        .iter()
        .filter(|g| !as_app(g))
        .cloned()
        .collect()
}

/// The body of a mint: the repositories and the permissions it asks,
/// and nothing else.
#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Asked {
    repositories: Vec<String>,
    permissions: BTreeMap<String, String>,
}

/// A mint of `web` alone with `permissions`.
pub(super) fn of_web(permissions: &[(&str, &str)]) -> Asked {
    of_repo("web", permissions)
}

/// A mint of the repository named `name` alone with `permissions`.
pub(super) fn of_repo(name: &str, permissions: &[(&str, &str)]) -> Asked {
    Asked {
        repositories: vec![name.to_owned()],
        permissions: permissions
            .iter()
            .map(|(n, l)| ((*n).to_owned(), (*l).to_owned()))
            .collect(),
    }
}

/// The bodies of the mints asked of the fake, in order.
pub(super) fn mints(sup: &Fake) -> Vec<Asked> {
    sup.got
        .lock()
        .unwrap()
        .iter()
        .filter(|g| is_mint(g))
        .map(|g| serde_json::from_slice(&g.body).unwrap())
        .collect()
}

/// A factory's binding, for the laws.
fn bound(factory: &str, repo: &str, own_app: bool) -> Bound {
    Bound {
        factory: factory.into(),
        repo: repo.into(),
        origins: Some(BTreeMap::from([
            (API.to_owned(), true),
            (ELSEWHERE.to_owned(), true),
            ("files.supplier.test".to_owned(), false),
        ])),
        own_app,
        row: false,
        workshop: false,
    }
}

/// A listener whose client a is acme-web (acme/web), b is beta-web
/// (beta/web) and c is solo-web (solo/web, its own App), minting with
/// `app` at the fake at `addr`, which answers as GitHub's API at [`API`]
/// and as every supplier.
pub(super) async fn start_minting(addr: SocketAddr, app: Option<App>) -> Running {
    start_reaching(addr, app, None, GITHUB_WEB, Some(table())).await
}

/// The sign-in client of the laws, as github-client's fake knows it.
pub(super) const CLIENT_ID: &str = "client-id";
pub(super) const CLIENT_SECRET: &str = "client-secret";

/// A listener as [`start_minting`]'s with no App, whose sign-in exchange
/// goes to GitHub's web root `web` as the client `client`, when given.
async fn start_signing(web: &str, client: Option<(&str, &str)>) -> Running {
    let unused: SocketAddr = "127.0.0.1:9".parse().unwrap();
    start_reaching(unused, None, map_client(client), web, None).await
}

/// A listener as [`start_signing`]'s whose supplier is the minting fake at
/// `addr`, which also answers the `GET /user` of the version 2 answer.
pub(super) async fn start_signing_at(
    addr: SocketAddr,
    client: Option<(&str, &str)>,
    web: &str,
) -> Running {
    start_reaching(addr, None, map_client(client), web, None).await
}

fn map_client(client: Option<(&str, &str)>) -> Option<signin::Client> {
    client.map(|(id, secret)| signin::Client::new(id.into(), secret.into()))
}

async fn start_reaching(
    addr: SocketAddr,
    app: Option<App>,
    client: Option<signin::Client>,
    web: &str,
    table: Option<Arc<ReachTable>>,
) -> Running {
    let dir = testing::TestDir::new("gateway-adapter-mint");
    let mut pins = Pins::new();
    pins.insert(pin_of("a"), bound("acme-web", "acme/web", false));
    pins.insert(pin_of("b"), bound("beta-web", "beta/web", false));
    pins.insert(pin_of("c"), bound("solo-web", "solo/web", true));
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        name: LISTENER_NAME.to_owned(),
        pins,
        by_factory: BTreeMap::new(),
        rows: Some(dir.path().join("rows.json")),
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier_at(addr));
    let holder = Arc::new(Holder::new(app, client));
    let shown = Shown::fixed(&["acme/web", "beta/web", "solo/web"], &[]);
    ready.minter = Arc::new(
        Minter::new(Arc::clone(&holder), API)
            .with_settings(Some("acme/settings".to_owned()), shown),
    );
    ready.signin = Arc::new(Exchanger::new(holder, web, API));
    // The origins map is made before the table moves into the listener.
    let entry_origins = table.as_ref().map(|_| {
        // Each host is its own id here, as the rows of [`REACH`] name it.
        let held = |host: &str, credential| Origin {
            id: host.to_owned(),
            host: host.to_owned(),
            credential,
        };
        Arc::new(origin_hosts(&[
            held(API, true),
            held(ELSEWHERE, true),
            held("files.supplier.test", false),
        ]))
    });
    ready.table = table;
    ready.entry_origins = entry_origins;
    let records = ready.records.clone();
    let live = Arc::clone(&ready.live);
    let folder = dir.path().to_path_buf();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let local = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    Running {
        addr: local,
        records,
        live,
        dir: folder,
        _dir: dir,
    }
}

pub(super) async fn send_as(run: &Running, letter: &str, text: &str) -> String {
    send(
        run.addr,
        client(&[&version::TLS13], Some(letter), ALPN_H1),
        text,
    )
    .await
    .unwrap()
}

fn adapter_get(target: &str, permissions: &str, deadline: &str) -> String {
    request(
        "GET",
        "adapter",
        target,
        &format!("Tehas-Permissions: {permissions}\r\n"),
        "",
        deadline,
    )
}

fn cycle(permissions: &str, deadline: &str) -> String {
    format!(
        "POST /v1/mint/cycle HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: req-c\r\n\
         Tehas-Deadline: {deadline}\r\nTehas-Permissions: {permissions}\r\n\
         Connection: close\r\n\r\n"
    )
}

fn signin_by(content_type: &str, body: &str, deadline: &str) -> String {
    format!(
        "POST /v1/signin/exchange HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: req-s\r\n\
         Tehas-Deadline: {deadline}\r\nContent-Type: {content_type}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn signin(content_type: &str, body: &str) -> String {
    signin_by(content_type, body, FAR)
}

/// The spec's form of a sign-in exchange.
const GOOD_SIGNIN: &str = "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb\"}";

/// A path of `repo` on GitHub's API, as github-client writes a
/// repository's paths, then `rest`.
fn repo_path(repo: &str, rest: &str) -> String {
    installation_path(repo)
        .unwrap()
        .replace("/installation", rest)
}

fn acme_issues() -> String {
    format!("{API}{}", repo_path("acme/web", "/issues?state=open"))
}

pub(super) fn soon(seconds: i64) -> String {
    (Utc::now() + chrono::Duration::seconds(seconds)).to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Every byte the listener wrote beside its records.
pub(super) fn written(run: &Running) -> String {
    let mut all = String::new();
    for entry in std::fs::read_dir(run.records.parent().unwrap()).unwrap() {
        all.push_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap_or_default());
    }
    all
}

/// Every byte the fake saw, heads and bodies.
pub(super) fn seen_bytes(sup: &Fake) -> String {
    let mut all = String::new();
    for g in sup.got.lock().unwrap().iter() {
        all.push_str(&g.method);
        all.push_str(&g.target);
        for (n, v) in &g.headers {
            all.push_str(n);
            all.push_str(&String::from_utf8_lossy(v));
        }
        all.push_str(&String::from_utf8_lossy(&g.body));
    }
    all
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(c) if c.is_ascii_whitespace()) {
        i += 1;
    }
    i
}

/// The string that starts at `at` with its opening quote, and the byte
/// right after its closing one. An escape carries the byte after the
/// backslash with it, so a quote or a brace inside a value is never
/// taken for structure.
fn read_string<'a>(b: &[u8], at: usize, body: &'a str) -> (&'a str, usize) {
    assert_eq!(b.get(at), Some(&b'"'), "no string at byte {at} of {body}");
    let mut i = at + 1;
    while let Some(c) = b.get(i) {
        match c {
            b'\\' => i += 2,
            b'"' => return (&body[at + 1..i], i + 1),
            _ => i += 1,
        }
    }
    panic!("the string at byte {at} never closes in {body}");
}

/// The byte right after the JSON value that starts at `at`.
fn after_value(b: &[u8], at: usize, body: &str) -> usize {
    let Some(c) = b.get(at) else {
        panic!("no value at byte {at} of {body}");
    };
    match c {
        b'"' => read_string(b, at, body).1,
        b'{' => object_members(body, at).1,
        b'[' => {
            let mut i = skip_ws(b, at + 1);
            if b.get(i) == Some(&b']') {
                return i + 1;
            }
            loop {
                i = skip_ws(b, after_value(b, skip_ws(b, i), body));
                match b.get(i) {
                    Some(b',') => i = skip_ws(b, i + 1),
                    Some(b']') => return i + 1,
                    other => panic!(
                        "byte {i} is neither a comma nor a closing bracket in {body}: {other:?}"
                    ),
                }
            }
        }
        _ => {
            // A number, true, false or null: the run of its characters.
            let mut j = at;
            while matches!(b.get(j), Some(x) if x.is_ascii_alphanumeric() || matches!(x, b'-' | b'+' | b'.'))
            {
                j += 1;
            }
            assert!(j > at, "no value at byte {at} of {body}");
            j
        }
    }
}

/// The keys of the object whose `{` sits at `open`, in the order they
/// were written, each once for each time it was written, with the byte
/// at which its value starts, and the byte right after the object's
/// closing brace.
fn object_members(body: &str, open: usize) -> (Vec<(String, usize)>, usize) {
    let b = body.as_bytes();
    assert_eq!(
        b.get(open),
        Some(&b'{'),
        "no object opens at byte {open} of {body}"
    );
    let mut members = Vec::new();
    let mut i = skip_ws(b, open + 1);
    if b.get(i) == Some(&b'}') {
        return (members, i + 1);
    }
    loop {
        let (key, after) = read_string(b, skip_ws(b, i), body);
        i = skip_ws(b, after);
        assert_eq!(
            b.get(i),
            Some(&b':'),
            "no colon after the key {key:?} in {body}"
        );
        let value = skip_ws(b, i + 1);
        members.push((key.to_owned(), value));
        i = skip_ws(b, after_value(b, value, body));
        match b.get(i) {
            Some(b',') => i = skip_ws(b, i + 1),
            Some(b'}') => return (members, i + 1),
            other => {
                panic!("byte {i} is neither a comma nor the closing brace in {body}: {other:?}")
            }
        }
    }
}

/// The raw answer body writes exactly these top level keys, in this
/// order, none repeated and none left in: the bytes are read as
/// written. Sorting the parsed keys cannot say this: serde_json's map
/// would answer either way.
#[track_caller]
pub(super) fn keys_written_in_order(body: &str, keys: &[&str]) {
    let members = object_members(body, 0).0;
    let got: Vec<&str> = members.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        got, keys,
        "the top level keys of the answer, as written: {body}"
    );
}

/// The same for the keys of the one object of the `repositories` array.
#[track_caller]
fn repository_keys_written_in_order(body: &str, keys: &[&str]) {
    let (members, _) = object_members(body, 0);
    let (_, repos) = members
        .into_iter()
        .find(|(k, _)| k == "repositories")
        .unwrap_or_else(|| panic!("no repositories key in the answer: {body}"));
    let b = body.as_bytes();
    assert_eq!(b[repos], b'[', "repositories is not an array: {body}");
    let only = skip_ws(b, repos + 1);
    let members = object_members(body, only).0;
    let got: Vec<&str> = members.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        got, keys,
        "the keys of the one repository, as written: {body}"
    );
}

/// The secrets no answer and no record may hold: the App key's body, a
/// JSON web token, and (with `token_too`) a minted token.
#[track_caller]
pub(super) fn holds_no_secret(what: &str, text: &str, token_too: bool) {
    for line in app().pem.lines().filter(|l| !l.starts_with("-----")) {
        assert!(!text.contains(line), "{what} holds the App key");
    }
    assert!(!text.contains("eyJ"), "{what} holds a JSON web token");
    if token_too {
        assert!(!text.contains(MINTED), "{what} holds a minted token");
    }
}

/// The App key went nowhere: not to the fake, not to any record.
#[track_caller]
pub(super) fn key_went_nowhere(sup: &Fake, run: &Running) {
    let (seen, written) = (seen_bytes(sup), written(run));
    for line in app().pem.lines().filter(|l| !l.starts_with("-----")) {
        assert!(!seen.contains(line), "the App key was sent");
        assert!(!written.contains(line), "the App key was written");
    }
}

#[tokio::test]
async fn adapter_mints_once_narrowed_and_forwards_with_that_token_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(body_of(&got), "{\"items\":[1,2]}");
    assert_eq!(
        header_of(&got, "x-github-request-id"),
        Some("ABCD:1234:5678")
    );
    for gone in ["set-cookie", "www-authenticate"] {
        assert_eq!(header_of(&got, gone), None, "{gone} passed back");
    }
    holds_no_secret("the answer", &got, true);
    assert_eq!(
        mints(&sup),
        [read_asked()],
        "one mint, of the factory's one repository and the list's pairs"
    );
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token, and nothing of the factory's"
    );
    assert_eq!(out[0].header("host"), Some(API.as_bytes()));
    assert_eq!(out[0].header("tehas-permissions"), None);
    assert_eq!(out[0].header("tehas-request-id"), Some(&b"req-9"[..]));
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("adapter"));
    assert_eq!(l.request_id.as_deref(), Some("req-9"));
    assert_eq!(l.supplier_request_id.as_deref(), Some("ABCD:1234:5678"));
    assert_eq!(l.status, 200);
    holds_no_secret("the record", text, true);
    holds_no_secret("the records' folder", &written(&run), true);
    key_went_nowhere(&sup, &run);
}

#[tokio::test]
async fn adapter_never_takes_the_factorys_authorization() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let text = request(
        "GET",
        "adapter",
        &acme_issues(),
        "Tehas-Permissions: issues:read\r\nAuthorization: Bearer factory-own\r\n",
        "",
        FAR,
    );
    let got = send_a(&run, &text).await;
    assert_eq!(status_of(&got), 400, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn a_token_is_kept_per_factory_and_exact_permission_set_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let beta = format!("{API}{}", repo_path("beta/web", "/issues"));
    let auth = |sup: &Fake| {
        forwarded(sup)
            .last()
            .and_then(|g| g.header("authorization").map(<[u8]>::to_vec))
            .unwrap()
    };
    // The same list twice, in another order the second time: one mint.
    for permissions in [READ_LIST, READ_BACK] {
        let got = send_a(&run, &adapter_get(&acme_issues(), permissions, FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
    }
    assert_eq!(mints(&sup).len(), 1, "the same list is kept, in any order");
    assert_eq!(auth(&sup), format!("Bearer {MINTED}1").into_bytes());
    // The session list of the same factory: a mint of its own.
    send_a(&run, &adapter_get(&acme_issues(), SESSION_LIST, FAR)).await;
    assert_eq!(mints(&sup).len(), 2);
    assert_eq!(auth(&sup), format!("Bearer {MINTED}2").into_bytes());
    // The read list from another factory: never the first factory's token.
    let got = send_as(&run, "b", &adapter_get(&beta, READ_LIST, FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 3);
    assert_eq!(auth(&sup), format!("Bearer {MINTED}3").into_bytes());
    assert_eq!(mints(&sup)[2], read_asked());
    // A cycle's credential is never served from the adapter's keep, nor
    // kept: each asks a mint of its own.
    for n in [4, 5] {
        let got = send_a(&run, &cycle(SESSION_LIST, FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
        assert!(body_of(&got).contains(&format!("{MINTED}{n}\"")), "{got}");
    }
    assert_eq!(mints(&sup).len(), 5);
    // And the adapter's keep still holds its own.
    send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
    assert_eq!(mints(&sup).len(), 5);
    assert_eq!(auth(&sup), format!("Bearer {MINTED}1").into_bytes());
}

#[tokio::test]
async fn a_token_close_to_its_expiry_is_not_kept() {
    let sup = fake("supplier", github(Goes::Short)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for _ in 0..2 {
        let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
    }
    assert_eq!(mints(&sup).len(), 2, "five minutes left is too few to keep");
}

#[tokio::test]
async fn a_mint_github_refuses_or_fails_is_a_named_error_with_nothing_sent() {
    for status in [401, 403, 404, 422, 500, 503] {
        let sup = fake("supplier", github(Goes::Status(status))).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
        assert_eq!(status_of(&got), 502, "{status}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"), "{status}");
        holds_no_secret("the answer", &got, true);
        assert!(
            forwarded(&sup).is_empty(),
            "{status}: nothing sent upstream"
        );
        let got = send_a(&run, &cycle(SESSION_LIST, FAR)).await;
        assert_eq!(status_of(&got), 502, "{status}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"), "{status}");
        holds_no_secret("the answer", &got, true);
        let lines = lines(&run.records, 2).await;
        assert_eq!(lines[0].0.status, 502);
        assert_eq!(lines[0].0.request_id.as_deref(), Some("req-9"));
        assert_eq!(lines[1].0.class.as_deref(), Some("mint"));
        assert_eq!(lines[1].0.request_id.as_deref(), Some("req-c"));
        assert_eq!(lines[1].0.status, 502);
        // GitHub's request id of the refused mint is kept on each line.
        for (l, _) in &lines {
            assert_eq!(
                l.supplier_request_id.as_deref(),
                Some("MINT:refused"),
                "{status}"
            );
        }
        key_went_nowhere(&sup, &run);
    }
}

#[tokio::test]
async fn a_mint_wider_than_asked_is_refused_and_never_used() {
    let sup = fake("supplier", github(Goes::Wider)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    let got = send_a(&run, &cycle(SESSION_LIST, FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    holds_no_secret("the answer", &got, true);
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
}

#[tokio::test]
async fn a_mint_past_the_deadline_is_cut_with_nothing_sent() {
    let sup = fake("supplier", github(Goes::Hang)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let started = std::time::Instant::now();
    let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, &soon(3))).await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    let got = send_a(&run, &cycle(SESSION_LIST, &soon(3))).await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "cut at the deadline"
    );
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
}

#[tokio::test]
async fn a_deadline_already_past_mints_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let past = "2000-01-01T00:00:00Z";
    for text in [
        adapter_get(&acme_issues(), READ_LIST, past),
        cycle(SESSION_LIST, past),
        signin_by("application/json", GOOD_SIGNIN, past),
        super::app_laws::app_ask("req-d", past),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 503, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn a_permission_the_app_lacks_or_a_level_above_its_own_is_refused_before_a_mint() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for permissions in [
        "administration:write",
        "issues:write",
        "contents:read secrets:read",
    ] {
        let got = send_a(&run, &adapter_get(&acme_issues(), permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
        let got = send_a(&run, &cycle(permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
        holds_no_secret("the answer", &got, true);
    }
    assert!(mints(&sup).is_empty(), "nothing minted");
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
}

#[tokio::test]
async fn mint_cycle_refuses_more_than_the_cycles_bound_before_github() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // Checks alone, metadata beside a list, and the full list with
    // `checks` at the wrong level and no `metadata`: none of the four is
    // it, and none is minted.
    for permissions in [
        "checks:write",
        "contents:write metadata:read",
        "actions:read checks:write contents:write issues:write pull_requests:write statuses:read",
    ] {
        let got = send_a(&run, &cycle(permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
    }
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
    // The same names off the table are refused on adapter the same way.
    let got = send_a(&run, &adapter_get(&acme_issues(), "checks:write", FAR)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
}

#[tokio::test]
async fn an_organisation_level_permission_is_refused_before_github_is_asked() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // The fake's installation grants both: only the list refuses them.
    for permissions in [
        "members:read",
        "organization_administration:write",
        "issues:read members:read",
    ] {
        let got = send_a(&run, &adapter_get(&acme_issues(), permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
        let got = send_a(&run, &cycle(permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
    }
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
}

#[tokio::test]
async fn a_mint_answer_that_does_not_say_it_is_narrow_is_never_used() {
    for goes in [Goes::Unlisted, Goes::Every] {
        let sup = fake("supplier", github(goes)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        let got = send_a(&run, &cycle(SESSION_LIST, FAR)).await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        holds_no_secret("the answer", &got, true);
        assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
    }
}

#[tokio::test]
async fn a_mint_answered_in_another_content_coding_is_the_mint_word() {
    let sup = fake("supplier", github(Goes::Gzip)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    let got = send_a(&run, &cycle(SESSION_LIST, FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
    // GitHub's request id of each refused answer is kept on its line.
    let lines = lines(&run.records, 2).await;
    assert_eq!(lines[0].0.supplier_request_id.as_deref(), Some("MINT:1"));
    assert_eq!(lines[1].0.supplier_request_id.as_deref(), Some("MINT:2"));
}

#[tokio::test]
async fn an_installation_look_up_answered_in_another_content_coding_mints_nothing() {
    let sup = fake("supplier", github(Goes::LookupGzip)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    let got = send_a(&run, &cycle(SESSION_LIST, FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    assert!(mints(&sup).is_empty(), "no mint asked");
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
    // GitHub's request id of the look up is kept on each line.
    for (l, _) in lines(&run.records, 2).await {
        assert_eq!(l.supplier_request_id.as_deref(), Some("LOOKUP:1"));
    }
}

#[tokio::test]
async fn adapter_to_a_host_that_is_not_githubs_api_mints_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &adapter_get(&format!("{ELSEWHERE}/items"), READ_LIST, FAR),
    )
    .await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn a_factory_with_its_own_app_is_refused_by_name() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for text in [
        adapter_get(
            &format!("{API}{}", repo_path("solo/web", "/issues")),
            READ_LIST,
            FAR,
        ),
        cycle(SESSION_LIST, FAR),
        signin("application/json", GOOD_SIGNIN),
        super::app_laws::app_ask("req-o", FAR),
    ] {
        let got = send_as(&run, "c", &text).await;
        assert_eq!(status_of(&got), 503, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("own-app"));
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn without_an_app_nothing_is_minted() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, None).await;
    for text in [
        adapter_get(&acme_issues(), READ_LIST, FAR),
        cycle(SESSION_LIST, FAR),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 503, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    }
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_unknown_pin_mints_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let dir = testing::TestDir::new("gateway-adapter-mint-pin");
    let mut pins = Pins::new();
    pins.insert(pin_of("a"), bound("acme-web", "acme/web", false));
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        name: LISTENER_NAME.to_owned(),
        pins,
        by_factory: BTreeMap::new(),
        rows: None,
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier_at(sup.addr));
    let holder = Arc::new(Holder::new(Some(app()), None));
    ready.minter = Arc::new(Minter::new(holder, API));
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    for text in [
        cycle(SESSION_LIST, FAR),
        adapter_get(&acme_issues(), READ_LIST, FAR),
        super::app_laws::app_ask("req-u", FAR),
    ] {
        let got = send(addr, client(&[&version::TLS13], Some("c"), ALPN_H1), &text).await;
        refused_in_handshake(&got);
    }
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn mint_cycle_answers_the_narrowed_token_and_its_expiry() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &cycle("contents:write pull_requests:write issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(header_of(&got, "cache-control"), Some("no-store"));
    assert_eq!(header_of(&got, "x-github-request-id"), Some("MINT:1"));
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None);
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    assert_eq!(answer["token"], json!(format!("{MINTED}1")));
    assert_eq!(answer["expires_at"], json!(EXPIRES));
    assert_eq!(
        mints(&sup),
        [of_web(&[
            ("contents", "write"),
            ("pull_requests", "write"),
            ("issues", "read")
        ])]
    );
    assert!(forwarded(&sup).is_empty(), "a mint forwards nothing");
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("mint"));
    assert_eq!(l.request_id.as_deref(), Some("req-c"));
    assert_eq!(l.supplier_request_id.as_deref(), Some("MINT:1"));
    assert_eq!(l.status, 200);
    holds_no_secret("the record", text, true);
    holds_no_secret("the records' folder", &written(&run), true);
    holds_no_secret("the answer", &got, false);
    key_went_nowhere(&sup, &run);
}

/// The cycle's answer is exactly four keys, and nothing else of GitHub's
/// answer (its `repository_selection`, its `installation`) passes through.
#[tokio::test]
async fn the_cycle_answer_holds_exactly_the_four_keys() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &cycle("contents:write pull_requests:write issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    let mut keys: Vec<&String> = answer.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["expires_at", "permissions", "repositories", "token"]);
    // And exactly these keys, in the order the contract names them, as
    // written: the pins the sorted keys cannot hold, none repeated and
    // none left in.
    keys_written_in_order(
        body_of(&got),
        &["token", "expires_at", "permissions", "repositories"],
    );
}

/// The token's permissions go out as GitHub answered them: the three the
/// cycle asked, and GitHub's `metadata` at `read` beside them, which a
/// check of the answer against the bound must take.
#[tokio::test]
async fn the_cycle_answer_hands_on_the_permissions_as_answered_with_metadata_read() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &cycle("contents:write pull_requests:write issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    assert_eq!(
        answer["permissions"],
        json!({
            "contents": "write",
            "pull_requests": "write",
            "issues": "read",
            "metadata": "read",
        })
    );
    assert_eq!(answer["permissions"]["metadata"], "read");
}

/// The repositories are one object, no more and no less: GitHub's id of
/// the factory's repository, its name and its full name.
#[tokio::test]
async fn the_cycle_answer_carries_the_one_repository_with_its_id_name_and_full_name() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &cycle("contents:write pull_requests:write issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    let repos = answer["repositories"].as_array().unwrap();
    assert_eq!(repos.len(), 1, "{:?}", answer["repositories"]);
    let only = repos[0].as_object().unwrap();
    let mut keys: Vec<&String> = only.keys().collect();
    keys.sort();
    assert_eq!(keys, ["full_name", "id", "name"]);
    // Written in the order the contract names them, as the body shows:
    // the pins the sorted keys cannot hold, none repeated and none left
    // in.
    repository_keys_written_in_order(body_of(&got), &["id", "name", "full_name"]);
    assert_eq!(only["id"], json!(REPOSITORY_ID));
    assert_eq!(only["name"], json!("web"));
    assert_eq!(only["full_name"], json!("acme/web"));
}

/// A GitHub answer that cannot be read into the one named repository is
/// `502` with `mint`, with no token in the body and GitHub's request id
/// on the record, as the wider and unlisted answers are: the two entries
/// (which `narrow` alone takes), the entry with no id, the one with no
/// full name, and the one whose full name names another owner.
#[tokio::test]
async fn a_cycle_answer_that_cannot_name_the_one_repository_is_refused_as_mint() {
    for goes in [Goes::Two, Goes::NoId, Goes::NoFullName, Goes::OtherOwner] {
        let sup = fake("supplier", github(goes)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(
            &run,
            &cycle("contents:write pull_requests:write issues:read", FAR),
        )
        .await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        holds_no_secret("the answer", &got, true);
        assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
        let lines = lines(&run.records, 1).await;
        assert_eq!(lines[0].0.supplier_request_id.as_deref(), Some("MINT:1"));
    }
}

/// The stricter repository read is the cycle's alone: the `adapter` class
/// still takes what `narrow` takes, the two entries among them, and uses
/// the token and nothing else of GitHub's answer.
#[tokio::test]
async fn the_adapter_class_still_takes_what_the_cycle_refuses() {
    for goes in [Goes::Two, Goes::NoId, Goes::NoFullName, Goes::OtherOwner] {
        let sup = fake("supplier", github(goes)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
        let sent = forwarded(&sup);
        assert_eq!(sent.len(), 1, "one forwarded: {sent:#?}");
        assert!(
            sent[0]
                .header("authorization")
                .is_some_and(|a| a.starts_with(b"Bearer minted-token-")),
            "the forwarded request carries the minted token"
        );
    }
}

#[tokio::test]
async fn signin_refuses_a_body_not_of_its_form_and_sends_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let bad = [
        ("application/json", "{}"),
        ("application/json", "not json"),
        ("application/json", "[\"c0de\"]"),
        ("application/json", "{\"code\":\"c0de\"}"),
        (
            "application/json",
            "{\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb\",\"client_secret\":\"x\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"code\":\"c1de\",\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"\",\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c 0\",\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":7,\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"http://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://u@a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test:99999/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test:0/cb\"}",
        ),
        // A fragment (RFC 6749, 3.1.2), even an empty one, and a scheme
        // not in lower case.
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb#frag\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb#\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"HTTPS://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"Https://a.test/cb\"}",
        ),
        (
            "application/x-www-form-urlencoded",
            "code=c0de&redirect_uri=x",
        ),
        ("text/plain", GOOD_SIGNIN),
    ];
    for (content_type, body) in bad {
        let got = send_a(&run, &signin(content_type, body)).await;
        assert_eq!(status_of(&got), 400, "{body}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"), "{body}");
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing sent");
    // The spec's form passes the form check; with no sign-in client in the
    // settings the exchange is not served.
    let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing sent");
    let lines = lines(&run.records, bad.len() + 1).await;
    for (l, _) in &lines {
        assert_eq!(l.class.as_deref(), Some("signin"));
        assert_eq!(l.request_id.as_deref(), Some("req-s"));
    }
    assert!(
        !written(&run).contains("c0de"),
        "the code is never recorded"
    );
}

/// A sign-in body of `code` coming back to `redirect`.
fn signin_of(code: &str, redirect: &str) -> String {
    json!({"code": code, "redirect_uri": redirect}).to_string()
}

/// The person's token, as the web root's fake grants it: the word no
/// answer's refusal, record or log line may hold, and the token the laws
/// find in the exchange's answer alone.
pub(super) const USER_TOKEN: &str = "gho_fakeuser";

/// The GitHub web root of the sign-in laws, answering as GitHub answers
/// the web flow: a client of another secret is refused with the client's
/// word, the code `bad` with the code's own word in a `200`, `forever` is
/// granted a token that says no time, and any other code is traded for the
/// person's token of eight hours, as an App's user tokens are.
pub(super) fn webflow() -> Script {
    Script::Route(Arc::new(move |got: &Got| {
        if got.method == "POST" && got.target == app::WEB_TOKEN_PATH {
            let body: serde_json::Value = serde_json::from_slice(&got.body).unwrap_or_default();
            let answer = if body["client_secret"] != json!(CLIENT_SECRET) {
                json!({"error": "incorrect_client_credentials"})
            } else if body["code"] == json!("bad") {
                json!({"error": "bad_verification_code"})
            } else if body["code"] == json!("forever") {
                json!({"access_token": USER_TOKEN, "token_type": "bearer"})
            } else {
                json!({
                    "access_token": USER_TOKEN,
                    "expires_in": 28_800,
                    "refresh_token": "fake-refresh-web",
                    "refresh_token_expires_in": 15_897_600,
                    "token_type": "bearer",
                    "scope": "",
                })
            };
            return (
                200,
                json_headers("WEB:1"),
                answer.to_string().into_bytes(),
                Duration::ZERO,
            );
        }
        (404, json_headers("WEB:404"), b"{}".to_vec(), Duration::ZERO)
    }))
}

/// What the web root saw: method, path, the request's `Authorization` as
/// it came (the exchange sends none), and the body as the text it arrived in.
fn web_calls(gh: &Fake) -> Vec<(String, String, String, String)> {
    gh.got
        .lock()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g.method.clone(),
                g.target.clone(),
                g.header("authorization")
                    .map(|v| String::from_utf8_lossy(v).to_string())
                    .unwrap_or_default(),
                String::from_utf8_lossy(&g.body).into_owned(),
            )
        })
        .collect()
}

/// The bytes no answer, record or log line of a sign-in may hold: the
/// client's secret, the code and the person's token.
#[track_caller]
fn holds_no_signin_secret(what: &str, text: &str, code: &str) {
    assert!(!text.contains(CLIENT_SECRET), "{what} holds the secret");
    assert!(!text.contains(code), "{what} holds the code");
    assert!(
        !text.contains(USER_TOKEN),
        "{what} holds the person's token"
    );
}

#[tokio::test]
async fn signin_exchanges_the_code_with_the_client_secret_and_answers_the_token_and_its_expiry() {
    let gh = webfake(webflow()).await;
    let run = start_signing(
        &format!("http://{}", gh.addr),
        Some((CLIENT_ID, CLIENT_SECRET)),
    )
    .await;
    let before = Utc::now();
    let redirect = "https://a.test/cb?x=1";
    let got = send_a(
        &run,
        &signin("application/json", &signin_of("c0de", redirect)),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(header_of(&got, "cache-control"), Some("no-store"));
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None);
    assert!(!got.contains(CLIENT_SECRET), "the answer holds the secret");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    let mut keys: Vec<&String> = answer.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        ["expires_at", "token"],
        "the token and its expiry, and nothing else"
    );
    assert_eq!(answer["token"], USER_TOKEN);
    let expires: DateTime<Utc> = answer["expires_at"].as_str().unwrap().parse().unwrap();
    // The fake grants eight hours.
    let hours = (expires - before).num_minutes();
    assert!((479..=481).contains(&hours), "{expires}");
    // One exchange, with the client and the code and the redirect URI as
    // given, in its body alone.
    let calls = web_calls(&gh);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let (method, _, auth, body) = &calls[0];
    assert_eq!(method, "POST");
    assert_eq!(auth, "");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(body).unwrap(),
        json!({
            "client_id": CLIENT_ID,
            "client_secret": CLIENT_SECRET,
            "code": "c0de",
            "redirect_uri": redirect,
        })
    );
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("signin"));
    assert_eq!(l.request_id.as_deref(), Some("req-s"));
    assert_eq!(l.status, 200);
    holds_no_signin_secret("the record", text, "c0de");
    holds_no_signin_secret("the records' folder", &written(&run), "c0de");
}

#[tokio::test]
async fn a_code_github_refuses_is_a_named_refusal_and_nothing_else() {
    let gh = webfake(webflow()).await;
    let run = start_signing(
        &format!("http://{}", gh.addr),
        Some((CLIENT_ID, CLIENT_SECRET)),
    )
    .await;
    let got = send_a(
        &run,
        &signin("application/json", &signin_of("bad", "https://a.test/cb")),
    )
    .await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("code"));
    // Nothing of GitHub's answer passes back.
    assert!(!got.contains("bad_verification_code"), "{got}");
    holds_no_signin_secret("the answer", &got, "bad");
    // A client GitHub does not take is the gateway's own failure, never
    // the person's code.
    let other = start_signing(
        &format!("http://{}", gh.addr),
        Some((CLIENT_ID, "another-secret")),
    )
    .await;
    let got = send_a(
        &other,
        &signin("application/json", &signin_of("c0de", "https://a.test/cb")),
    )
    .await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("signin"));
    assert!(!got.contains("another-secret"), "{got}");
    // A token with no expiry is no short lived token: GitHub's answer is
    // no sign-in, by a word of its own.
    let got = send_a(
        &run,
        &signin(
            "application/json",
            &signin_of("forever", "https://a.test/cb"),
        ),
    )
    .await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("signin"));
    holds_no_signin_secret("the answer", &got, "forever");
    let lines = lines(&run.records, 2).await;
    for (l, text) in &lines {
        assert_eq!(l.class.as_deref(), Some("signin"));
        assert_eq!(l.status, 502);
        holds_no_signin_secret("the record", text, "bad");
        holds_no_signin_secret("the record", text, "forever");
    }
    holds_no_signin_secret("the records' folder", &written(&run), "bad");
    holds_no_signin_secret("the records' folder", &written(&run), "forever");
}

/// A web root of GitHub's web flow that answers every exchange `status`
/// and `body`, with GitHub's request id `id`.
fn web_root(status: u16, body: &str, id: &str) -> testing::fake_http::Fake {
    let (body, id) = (body.to_owned(), id.to_owned());
    testing::fake_http::start_with(move |_| {
        testing::fake_http::Answer::new(status, body.as_str())
            .with_header("content-type", "application/json")
            .with_header("x-github-request-id", &id)
    })
}

#[tokio::test]
async fn only_githubs_refusal_of_the_code_is_the_code_word() {
    let error = |word: &str| json!({ "error": word }).to_string();
    let cases = [
        // GitHub's word for a code wrong, past its time or used.
        (200, error("bad_verification_code"), "code"),
        // The gateway's own client refused, a redirect URI GitHub does not
        // take, the person's unverified email, or any other word: the
        // exchange failed, not the code.
        (200, error("incorrect_client_credentials"), "signin"),
        (200, error("redirect_uri_mismatch"), "signin"),
        (200, error("unverified_user_email"), "signin"),
        (200, error("something_new"), "signin"),
        // A status not of success is read before any error word.
        (503, error("bad_verification_code"), "signin"),
        (400, error("bad_verification_code"), "signin"),
        (500, error("service_unavailable"), "signin"),
        (502, "{}".to_owned(), "signin"),
        (401, "not json".to_owned(), "signin"),
    ];
    for (status, body, word) in cases {
        let web = web_root(status, &body, "WEB:1");
        let run = start_signing(&web.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
        let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
        assert_eq!(status_of(&got), 502, "{status} {body}: {got}");
        assert_eq!(
            header_of(&got, UPSTREAM_ERROR),
            Some(word),
            "{status} {body}"
        );
        // Nothing of GitHub's answer passes back.
        assert!(!got.contains(&body), "{got}");
        for (_, text) in lines(&run.records, 1).await {
            holds_no_signin_secret("the record", &text, "c0de");
        }
        assert_eq!(web.seen().len(), 1, "one exchange");
    }
}

#[tokio::test]
async fn signin_records_githubs_request_id_of_a_good_a_refused_and_a_failed_exchange() {
    let cases = [
        (
            200,
            r#"{"access_token":"ghu_person","token_type":"bearer","expires_in":28800}"#,
            "WEB:good",
            200,
        ),
        (
            200,
            r#"{"error":"bad_verification_code"}"#,
            "WEB:refused",
            502,
        ),
        (
            200,
            r#"{"error":"incorrect_client_credentials"}"#,
            "WEB:client",
            502,
        ),
        (503, "{}", "WEB:down", 502),
    ];
    for (status, body, id, answered) in cases {
        let web = web_root(status, body, id);
        let run = start_signing(&web.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
        let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
        assert_eq!(status_of(&got), answered, "{id}: {got}");
        let lines = lines(&run.records, 1).await;
        let (l, text) = &lines[0];
        assert_eq!(l.class.as_deref(), Some("signin"));
        assert_eq!(l.request_id.as_deref(), Some("req-s"), "{id}");
        assert_eq!(l.supplier_request_id.as_deref(), Some(id), "{id}");
        assert_eq!(l.status, answered, "{id}");
        holds_no_signin_secret("the record", text, "c0de");
        assert!(
            !text.contains("ghu_person"),
            "{id}: the record holds the token"
        );
    }
}

#[tokio::test]
async fn signin_records_githubs_request_id_up_to_128_bytes_as_the_other_routes_do() {
    let good = r#"{"access_token":"ghu_person","token_type":"bearer","expires_in":28800}"#;
    for (id, recorded) in [("A".repeat(128), true), ("A".repeat(129), false)] {
        let web = web_root(200, good, &id);
        let run = start_signing(&web.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
        let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
        assert_eq!(status_of(&got), 200, "{got}");
        let lines = lines(&run.records, 1).await;
        assert_eq!(
            lines[0].0.supplier_request_id.as_deref(),
            recorded.then_some(id.as_str()),
            "{} bytes",
            id.len()
        );
    }
}

#[tokio::test]
async fn a_signin_exchange_past_the_deadline_is_cut() {
    // A web root that takes the connection and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = format!("http://{}", silent.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((tcp, _)) = silent.accept().await {
            held.push(tcp);
        }
    });
    let run = start_signing(&web, Some((CLIENT_ID, CLIENT_SECRET))).await;
    let started = std::time::Instant::now();
    let got = send_a(
        &run,
        &signin_by(
            "application/json",
            &signin_of("c0de", "https://a.test/cb"),
            &soon(3),
        ),
    )
    .await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "cut at the deadline"
    );
}

#[tokio::test]
async fn the_redirect_uri_is_passed_as_given_and_never_reached() {
    let gh = webfake(webflow()).await;
    // A host the redirect URI names, which must never be reached.
    let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = elsewhere.local_addr().unwrap().port();
    let reached = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&reached);
    tokio::spawn(async move {
        while elsewhere.accept().await.is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let run = start_signing(
        &format!("http://{}", gh.addr),
        Some((CLIENT_ID, CLIENT_SECRET)),
    )
    .await;
    for redirect in [
        format!("https://127.0.0.1:{port}/cb"),
        format!("https://localhost:{port}/cb?next=https://other.test/"),
    ] {
        let got = send_a(
            &run,
            &signin("application/json", &signin_of("c0de", &redirect)),
        )
        .await;
        assert_eq!(status_of(&got), 200, "{got}");
        let calls = web_calls(&gh);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&calls.last().unwrap().3).unwrap()["redirect_uri"],
            redirect.as_str()
        );
    }
    assert_eq!(web_calls(&gh).len(), 2, "GitHub's web root alone was asked");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        reached.load(Ordering::SeqCst),
        0,
        "the redirect URI was reached"
    );
}

#[tokio::test]
async fn without_a_signin_client_the_exchange_is_not_served() {
    let gh = webfake(webflow()).await;
    let run = start_signing(&format!("http://{}", gh.addr), None).await;
    let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    // A body not of the form is still the protocol's 400.
    let got = send_a(&run, &signin("application/json", "{}")).await;
    assert_eq!(status_of(&got), 400, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    assert!(web_calls(&gh).is_empty(), "nothing sent");
}

/// The table's `read` list whole, as one bound.
const READ_LIST: &str = "contents:read issues:read pull_requests:read";
/// The same list in another order: the table compares pair for pair, in
/// any order.
const READ_BACK: &str = "pull_requests:read issues:read contents:read";
/// The table's `session` list whole.
const SESSION_LIST: &str = "contents:write issues:read pull_requests:write";
/// The table's `full` list whole.
const FULL_LIST: &str = "actions:read checks:read contents:write issues:write metadata:read pull_requests:write statuses:read";

/// The mint of `web` the table's `read` list asks.
fn read_asked() -> Asked {
    of_web(&[
        ("contents", "read"),
        ("issues", "read"),
        ("pull_requests", "read"),
    ])
}

/// The reach the laws fence the forwarded classes with: the factory's
/// issues, pulls and its mint token behind a credentials word, a person's
/// `/user`, and a wordless `/zen`. No row of any other path: what stands
/// off these rows the listener does not serve.
const REACH: &str = r#"{
  "roots": [],
  "exact": [
    {
      "origin": "supplier.test",
      "method": "GET",
      "path": "@repo@/issues",
      "vars": {
        "owner": {"ty": "word", "source": "instance"},
        "name": {"ty": "word", "source": "instance"}
      },
      "keys": {"state": "word"},
      "body": null,
      "credential": "factory",
      "methods": ["repos.issues_list"]
    },
    {
      "origin": "supplier.test",
      "method": "POST",
      "path": "@repo@/issues",
      "vars": {
        "owner": {"ty": "word", "source": "instance"},
        "name": {"ty": "word", "source": "instance"}
      },
      "keys": {},
      "body": null,
      "credential": "factory",
      "methods": ["repos.issues_create"]
    },
    {
      "origin": "supplier.test",
      "method": "GET",
      "path": "@repo@/pulls",
      "vars": {
        "owner": {"ty": "word", "source": "instance"},
        "name": {"ty": "word", "source": "instance"}
      },
      "keys": {},
      "body": null,
      "credential": "factory",
      "methods": ["repos.pulls_list"]
    },
    {
      "origin": "supplier.test",
      "method": "GET",
      "path": "@repo@/token",
      "vars": {
        "owner": {"ty": "word", "source": "instance"},
        "name": {"ty": "word", "source": "instance"}
      },
      "keys": {},
      "body": null,
      "credential": "factory",
      "methods": ["credentials.mint"]
    },
    {
      "origin": "supplier.test",
      "method": "GET",
      "path": "@user@",
      "vars": {},
      "keys": {},
      "body": null,
      "credential": "person",
      "methods": ["account.read"]
    },
    {
      "origin": "files.supplier.test",
      "method": "GET",
      "path": "/zen",
      "vars": {},
      "keys": {},
      "body": null,
      "credential": "none",
      "methods": ["meta.zen"]
    }
  ]
}"#;

/// GitHub's paths are written by the adapter's own naming, never here:
/// `installation_path` gives a repository's root, the laws' rows keep the
/// entry's brace words in its place, and the person's path stands in the
/// clear, counted by the laws' own check. [`REACH`] names the two
/// markers.
fn repo_root() -> String {
    installation_path("acme/web")
        .expect("two names make a repository")
        .replace("acme/web", "{owner}/{name}")
        .replace("/installation", "")
}

/// As [`repo_root`], for the person's own path.
pub(super) fn user_path() -> String {
    "/user".to_owned()
}

/// The reach of [`REACH`]. Its rows are read by their shape alone, as the
/// entry reader will read the served ones; the laws' origin and names are
/// plain words, so the entry's own check is theirs to make, not the
/// fence's.
fn table() -> Arc<ReachTable> {
    let text = REACH
        .replace("@repo@", &repo_root())
        .replace("@user@", &user_path());
    Arc::new(serde_json::from_str(&text).unwrap())
}

/// A version 2 request of `class` for `target` (host, path and query)
/// with `extra` header lines and `body`, by deadline `deadline`.
pub(super) fn request_v2(
    method: &str,
    class: &str,
    target: &str,
    extra: &str,
    body: &str,
    deadline: &str,
) -> String {
    format!(
        "{method} /v2/{class}/{target} HTTP/1.1\r\nHost: localhost\r\n\
         Tehas-Request-Id: req-9\r\nTehas-Deadline: {deadline}\r\n\
         {extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A version 2 `adapter` request of `target` under the scope `scope`.
pub(super) fn adapter_v2(target: &str, scope: &str, deadline: &str) -> String {
    request_v2(
        "GET",
        "adapter",
        target,
        &format!("Tehas-Scope: {scope}\r\n"),
        "",
        deadline,
    )
}

/// The raw mint route asking `scope`, by `deadline`.
fn mint_route(scope: &str, deadline: &str) -> String {
    format!(
        "POST /v2/mint/{scope} HTTP/1.1\r\nHost: localhost\r\n\
         Tehas-Request-Id: req-m\r\nTehas-Deadline: {deadline}\r\n\
         Connection: close\r\n\r\n"
    )
}

/// A version 2 sign-in exchange of `body`.
pub(super) fn signin_v2(body: &str) -> String {
    format!(
        "POST /v2/signin/exchange HTTP/1.1\r\nHost: localhost\r\n\
         Tehas-Request-Id: req-s\r\nTehas-Deadline: {FAR}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The spec's form of a version 2 exchange: the code and its back.
pub(super) const GOOD_SIGNIN_V2: &str = "{\"code\":\"c0de\",\"back\":\"https://a.test/cb\"}";

#[tokio::test]
async fn the_mint_route_answers_the_token_its_expiry_its_scope_and_the_project() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &mint_route("session", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(header_of(&got, "cache-control"), Some("no-store"));
    assert_eq!(header_of(&got, "x-github-request-id"), Some("MINT:1"));
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None);
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    assert_eq!(answer["token"], json!(format!("{MINTED}1")));
    assert_eq!(answer["expires_at"], json!(EXPIRES));
    assert_eq!(answer["scope"], json!("session"));
    assert_eq!(
        answer["project"],
        json!({"id": REPOSITORY_ID.to_string(), "name": "acme/web"}),
        "the id as text and the name as owner/name, as the host reads them"
    );
    let mut keys: Vec<&String> = answer.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["expires_at", "project", "scope", "token"]);
    keys_written_in_order(body_of(&got), &["token", "expires_at", "scope", "project"]);
    assert_eq!(
        mints(&sup),
        [of_web(&[
            ("contents", "write"),
            ("issues", "read"),
            ("pull_requests", "write")
        ])]
    );
    assert!(forwarded(&sup).is_empty(), "a mint forwards nothing");
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("mint"));
    assert_eq!(l.request_id.as_deref(), Some("req-m"));
    assert_eq!(l.supplier_request_id.as_deref(), Some("MINT:1"));
    assert_eq!(l.status, 200);
    holds_no_secret("the record", text, true);
    holds_no_secret("the answer", &got, false);
    key_went_nowhere(&sup, &run);
}

#[tokio::test]
async fn the_mint_route_refuses_every_scope_it_may_not_mint() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // Of a grammar, but no raw scope: `403` and `scope`, nothing minted.
    for scope in ["full", "files", "tehas-files"] {
        let got = send_a(&run, &mint_route(scope, FAR)).await;
        assert_eq!(status_of(&got), 403, "{scope}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("scope"));
    }
    // Not of the grammar at all: the gate's `400` and `protocol`.
    for scope in [
        "Session",
        "session-",
        "9session",
        "a-word-over-thirty-two-characters-long",
    ] {
        let got = send_a(&run, &mint_route(scope, FAR)).await;
        assert_eq!(status_of(&got), 400, "{scope}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    }
    // And the route takes POST without a body alone.
    let got = send_a(&run, &mint_route("session", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 1);
    assert!(forwarded(&sup).is_empty());
}

/// The files reads, on the wire: the settings repository's row is given a
/// token that reads the files of that repository and does nothing else, in
/// the mint's own four keys. Another row and a factory get the refusal of
/// every word they may not ask, and so does the settings row itself where
/// it asks the word for a forwarded request; nothing is minted for any.
#[tokio::test]
async fn the_files_reads_are_minted_for_the_settings_rows_certificate_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let rows = [
        ("c", "0000abcd", SETTINGS_REPO),
        ("b", "0000abce", "acme/web"),
    ];
    let entry = port_site::entry::SHIPPED_LIST;
    let run = start_shipped_as(sup.addr, entry, None, &rows, None).await;
    let forwarding = adapter_v2(&format!("{}{}", shipped_api(), own_project()), "files", FAR);
    for (letter, text) in [
        ("a", mint_route("files", FAR)),
        ("b", mint_route("files", FAR)),
        ("c", mint_route("agent", FAR)),
        ("c", mint_route("full", FAR)),
        ("a", forwarding.clone()),
        ("c", forwarding.replace("acme", "beta")),
    ] {
        let got = send_as(&run, letter, &text).await;
        assert_eq!(status_of(&got), 403, "{letter}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("scope"), "{letter}");
        assert!(
            sup.got.lock().unwrap().is_empty(),
            "{letter}: nothing asked"
        );
    }
    let got = send_as(&run, "c", &mint_route("files", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    assert_eq!(
        answer,
        json!({
            "token": format!("{MINTED}1"),
            "expires_at": EXPIRES,
            "scope": "files",
            "project": {"id": REPOSITORY_ID.to_string(), "name": SETTINGS_REPO},
        })
    );
    assert_eq!(mints(&sup), [of_web(&[("contents", "read")])]);
    key_went_nowhere(&sup, &run);
}

#[tokio::test]
async fn the_mint_route_takes_its_scope_once_a_minute() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &mint_route("session", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    // The same scope inside its minute: `503` and `busy`, with nothing
    // asked of GitHub.
    let got = send_a(&run, &mint_route("session", FAR)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("busy"));
    assert_eq!(mints(&sup).len(), 1, "the refused mint asked nothing");
    // Another scope is a minute of its own.
    let got = send_a(&run, &mint_route("read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 2);
    // And so is another factory's, of the very same scope: two factories
    // that start in one minute both get their token.
    let got = send_as(&run, "b", &mint_route("session", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 3);
    let got = send_as(&run, "b", &mint_route("session", FAR)).await;
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("busy"), "{got}");
    assert_eq!(mints(&sup).len(), 3);
}

#[tokio::test]
async fn without_an_app_the_mint_route_is_not_served() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, None).await;
    let got = send_a(&run, &mint_route("session", FAR)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
}

#[tokio::test]
async fn the_adapter_of_version_two_mints_the_named_scope_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_v2(&acme_issues(), "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "{out:#?}");
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token"
    );
    assert_eq!(mints(&sup), [read_asked()]);
    let lines = lines(&run.records, 1).await;
    assert_eq!(lines[0].0.class.as_deref(), Some("adapter"));
    // The full scope mints the full list whole.
    let got = send_a(&run, &adapter_v2(&acme_issues(), "full", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 2);
    assert_eq!(
        mints(&sup)[1],
        of_web(&[
            ("actions", "read"),
            ("checks", "read"),
            ("contents", "write"),
            ("issues", "write"),
            ("metadata", "read"),
            ("pull_requests", "write"),
            ("statuses", "read"),
        ]),
        "GitHub is asked the full list whole"
    );
    // The second read of one factory and scope is the kept token.
    let got = send_a(&run, &adapter_v2(&acme_issues(), "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 2, "the read token is kept");
    // A scope the listener may not mint is refused before a mint.
    let got = send_a(&run, &adapter_v2(&acme_issues(), "files", FAR)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("scope"));
    assert_eq!(mints(&sup).len(), 2, "nothing more minted");
    assert_eq!(forwarded(&sup).len(), 3, "the refused scope sent nothing");
}

#[tokio::test]
async fn the_mint_table_refuses_every_bound_that_is_not_one_of_its_lists() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // A part of a list, a list with a name beside it: none of the four,
    // `403` and `permissions`, with nothing asked of GitHub.
    for permissions in [
        "contents:read",
        "contents:read issues:read",
        "contents:read issues:read pull_requests:read metadata:read",
        "contents:read issues:read pull_requests:write",
    ] {
        for text in [
            adapter_get(&acme_issues(), permissions, FAR),
            cycle(permissions, FAR),
        ] {
            let got = send_a(&run, &text).await;
            assert_eq!(status_of(&got), 403, "{permissions}: {got}");
            assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
        }
    }
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
    // The lists the table holds go through, whole: the read list and the
    // full list on adapter, the session list on the cycle.
    let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let got = send_a(&run, &adapter_get(&acme_issues(), FULL_LIST, FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let got = send_a(&run, &cycle(SESSION_LIST, FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 3, "one mint each");
}

#[tokio::test]
async fn a_request_no_row_of_the_reach_names_is_refused_before_a_mint() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    // The listener holds no reach: the entry rows await their reader.
    let run = start_reaching(sup.addr, Some(app()), None, GITHUB_WEB, None).await;
    let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("repository"));
    let got = send_a(&run, &adapter_v2(&acme_issues(), "read", FAR)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("repository"));
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
    // With the reach in hand, the row of the factory's issues goes, and a
    // path of no row does not.
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_v2(&acme_issues(), "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let got = send_a(
        &run,
        &adapter_v2(&format!("{API}{}", repo_path("acme/web", "")), "read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("repository"));
    let got = send_a(
        &run,
        &adapter_get(&format!("{ELSEWHERE}/items"), READ_LIST, FAR),
    )
    .await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
}

#[tokio::test]
async fn a_credentials_row_is_out_of_reach_of_the_plain_classes() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // The mint token's own row stands in the reach, behind a credentials
    // word: the `adapter` class reaches no further than its plain rows,
    // and the open class alone will read the others.
    let text = request_v2(
        "GET",
        "adapter",
        &format!("{API}{}", repo_path("acme/web", "/token")),
        "Tehas-Scope: read\r\n",
        "",
        FAR,
    );
    let got = send_a(&run, &text).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("repository"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn the_person_and_none_classes_are_fenced_by_their_rows_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let person = |target: &str, version_two: bool| {
        let auth = format!("Authorization: {PERSON_TOKEN}\r\n");
        if version_two {
            request_v2("GET", "person", target, &auth, "", FAR)
        } else {
            request("GET", "person", target, &auth, "", FAR)
        }
    };
    // The person's row of version 2 goes; the factory's rows are no
    // person's rows.
    let got = send_a(&run, &person(&format!("{API}/user"), true)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let got = send_a(&run, &person(&acme_issues(), true)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    // The wordless class, the same: its row alone, on a host it may
    // reach without any credential.
    let files = "files.supplier.test";
    let got = send_a(
        &run,
        &request_v2("GET", "none", &format!("{files}/zen"), "", "", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let got = send_a(
        &run,
        &request_v2(
            "GET",
            "none",
            &format!("{files}{}/issues?state=open", repo_path("acme/web", "")),
            "",
            "",
            FAR,
        ),
    )
    .await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    // Version 1 forwards both classes unfenced, as it always did.
    let got = send_a(&run, &person(&acme_issues(), false)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let got = send_a(
        &run,
        &none_get(&format!(
            "{}{}",
            files,
            repo_path("acme/web", "/issues?state=open")
        )),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert!(
        mints(&sup).is_empty(),
        "a forwarded request mints nothing of its own"
    );
}

#[tokio::test]
async fn one_mint_of_a_factory_is_under_way_at_a_time() {
    let sup = fake("supplier", github(Goes::Slow)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // The first mint holds the certificate's place while GitHub takes its
    // time. A second request of the same certificate waits for it, is cut
    // by its own deadline, and asks nothing of GitHub meanwhile: the fake
    // saw one look up and one mint, never two of each.
    let addr = run.addr;
    let first_text = adapter_get(&acme_issues(), READ_LIST, FAR);
    let second_text = adapter_get(&acme_issues(), READ_LIST, &soon(3));
    let (first, second) = tokio::join!(
        send(
            addr,
            client(&[&version::TLS13], Some("a"), ALPN_H1),
            &first_text
        ),
        async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            send(
                addr,
                client(&[&version::TLS13], Some("a"), ALPN_H1),
                &second_text,
            )
            .await
        }
    );
    let first = first.unwrap();
    let second = second.unwrap();
    assert_eq!(status_of(&first), 200, "{first}");
    assert_eq!(status_of(&second), 504, "{second}");
    assert_eq!(header_of(&second, UPSTREAM_ERROR), Some("deadline"));
    let asks: Vec<String> = {
        let held = sup.got.lock().unwrap();
        held.iter()
            .filter(|g| as_app(g))
            .map(|g| format!("{} {}", g.method, g.target))
            .collect()
    };
    assert_eq!(asks.len(), 2, "one look up and one mint: {asks:#?}");
    assert_eq!(
        forwarded(&sup).len(),
        1,
        "only the first request went upstream"
    );
}

#[tokio::test]
async fn a_refused_mint_is_not_kept_and_the_next_request_asks_again() {
    let sup = fake("supplier", github(Goes::Status(403))).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for n in 0..2 {
        let got = send_a(&run, &adapter_get(&acme_issues(), READ_LIST, FAR)).await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        assert_eq!(mints(&sup).len(), n + 1, "the refused mint is not kept");
    }
}

#[tokio::test]
async fn the_version_two_answer_carries_the_person_behind_their_token() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let gh = webfake(webflow()).await;
    let run = start_signing_at(
        sup.addr,
        Some((CLIENT_ID, CLIENT_SECRET)),
        &format!("http://{}", gh.addr),
    )
    .await;
    let got = send_a(&run, &signin_v2(GOOD_SIGNIN_V2)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(header_of(&got, "cache-control"), Some("no-store"));
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None);
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    let mut keys: Vec<&String> = answer.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["account", "expires_at", "token"]);
    assert_eq!(answer["token"], USER_TOKEN);
    assert_eq!(answer["account"]["id"], json!(7));
    assert_eq!(answer["account"]["login"], json!("acme-dev"));
    let mut person: Vec<&String> = answer["account"].as_object().unwrap().keys().collect();
    person.sort();
    assert_eq!(person, ["id", "login"]);
    keys_written_in_order(body_of(&got), &["token", "expires_at", "account"]);
    // The account was read of GitHub's API with the exchanged token, and
    // nothing else went upstream.
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "{out:#?}");
    assert_eq!(out[0].method, "GET");
    assert_eq!(out[0].target, user_path());
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {}", USER_TOKEN).as_bytes())
    );
    assert_eq!(web_calls(&gh).len(), 1, "one exchange at the web root");
    let lines = lines(&run.records, 1).await;
    assert_eq!(lines[0].0.class.as_deref(), Some("signin"));
    assert_eq!(lines[0].0.status, 200);
    holds_no_signin_secret("the record", &lines[0].1, "c0de");
    assert!(
        !written(&run).contains(USER_TOKEN),
        "the token goes in the answer alone"
    );
}

/// GitHub compares the address of an exchange with the one the person went
/// through, which is the one registered for the App: of a workshop on plain
/// http an http address, though its link comes spelled https. Every other
/// back goes as it was given.
#[tokio::test]
async fn an_exchange_names_the_address_the_workshop_is_registered_by() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let gh = webfake(webflow()).await;
    let root = format!("http://{}", gh.addr);
    let shipped = port_site::entry::SHIPPED_LIST;
    let run = start_shipped_at(sup.addr, Some(&root), shipped, None, &[], None).await;
    for (back, named) in [
        (
            "https://industry.tehas/auth/callback",
            "http://industry.tehas/auth/callback",
        ),
        (
            "https://chat.tehas/auth/callback",
            "http://chat.tehas/auth/callback",
        ),
        (
            "https://industry.tehas:8490/auth/callback",
            "https://industry.tehas:8490/auth/callback",
        ),
        (
            "https://industry.tehas.test/auth/callback",
            "https://industry.tehas.test/auth/callback",
        ),
        (
            "https://acme-web.tehas/auth/callback",
            "https://acme-web.tehas/auth/callback",
        ),
        ("https://a.test/cb", "https://a.test/cb"),
    ] {
        let body = json!({"code": "c0de", "back": back}).to_string();
        let got = send_a(&run, &signin_v2(&body)).await;
        assert_eq!(status_of(&got), 200, "{back}: {got}");
        let sent: serde_json::Value =
            serde_json::from_str(&web_calls(&gh).last().unwrap().3).unwrap();
        assert_eq!(sent["redirect_uri"], named, "{back}");
    }
}

#[tokio::test]
async fn a_person_github_does_not_name_fails_the_exchange() {
    let sup = fake("supplier", github(Goes::NoUser)).await;
    let gh = webfake(webflow()).await;
    let run = start_signing_at(
        sup.addr,
        Some((CLIENT_ID, CLIENT_SECRET)),
        &format!("http://{}", gh.addr),
    )
    .await;
    let got = send_a(&run, &signin_v2(GOOD_SIGNIN_V2)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("signin"));
    holds_no_signin_secret("the answer", &got, "c0de");
    // Version 1 needs no account: the same fake serves it whole.
    let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert!(mints(&sup).is_empty(), "a sign-in mints nothing");
}

#[tokio::test]
async fn the_version_two_signin_takes_its_own_form_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let gh = webfake(webflow()).await;
    let run = start_signing_at(
        sup.addr,
        Some((CLIENT_ID, CLIENT_SECRET)),
        &format!("http://{}", gh.addr),
    )
    .await;
    // The two names for the back, or neither: the protocol's refusal, and
    // nothing asked of GitHub.
    for body in [
        "{\"code\":\"c0de\",\"back\":\"https://a.test/cb\",\"redirect_uri\":\"https://a.test/cb\"}",
        "{\"code\":\"c0de\"}",
        "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb\"}",
    ] {
        let got = send_a(&run, &signin_v2(body)).await;
        assert_eq!(status_of(&got), 400, "{body}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing sent");
    assert!(web_calls(&gh).is_empty(), "nothing exchanged");
}

// The vetted entry as the product ships it: the reader's table and its
// origins, which the listener's Setup now reads at start (tehas-app/tehas-industry#3094).

/// The entry the product ships, read whole as its listener reads it.
pub(super) fn shipped() -> port_site::entry::Adapter {
    port_site::entry::adapter(
        port_site::entry::SHIPPED_LIST,
        port_site::entry::SHIPPED_PIN,
        port_site::entry::SHIPPED_WORLD,
    )
    .expect("the shipped entry reads")
}

/// The operations of the shipped entry: every released query by name,
/// with the hash the entry holds for its text. The board laws walk them
/// all, and the fixture of the release must agree with this map alone.
pub(super) fn shipped_operations() -> BTreeMap<String, String> {
    shipped().operations
}

/// The api host of the shipped entry: the rows' origin `api`, by host.
pub(super) fn shipped_api() -> String {
    shipped()
        .origins
        .iter()
        .find(|o| o.id == "api")
        .expect("the api origin the rows name")
        .host
        .clone()
}

/// The shipped root filled for the instance acme/web: the own project.
pub(super) fn own_project() -> String {
    shipped()
        .reach
        .roots
        .first()
        .expect("the shipped root")
        .path
        .replace("{owner}", "acme")
        .replace("{repo}", "web")
        .replace("{name}", "web")
}

/// The first word the shipped root bars: the word a folder may bear.
fn shipped_barred_word() -> String {
    shipped()
        .reach
        .roots
        .first()
        .and_then(|r| r.barred.first())
        .cloned()
        .expect("the shipped root bars a word")
}

/// The path of the shipped row that answers the contract port `port`.
fn shipped_row_path(port: &str) -> String {
    shipped()
        .reach
        .exact
        .iter()
        .find(|r| r.methods.iter().any(|m| m == port))
        .unwrap_or_else(|| panic!("no shipped row answers the port {port}"))
        .path
        .clone()
}

/// The path of the shipped row whose path ends in `tail`.
fn shipped_path_ending_in(tail: &str) -> String {
    shipped()
        .reach
        .exact
        .iter()
        .find(|r| r.path.ends_with(tail))
        .unwrap_or_else(|| panic!("no shipped row path ends in {tail}"))
        .path
        .clone()
}

/// The address the shipped entry keeps for its released queries: the
/// persisted document, with the origin that holds it and the path it
/// rides. The board laws derive their target from it and type no path.
pub(super) fn shipped_persisted() -> tehas_ports::Persisted {
    shipped()
        .reach
        .persisted
        .clone()
        .expect("the shipped entry names its persisted document")
}

/// The shipped list with the entry's state written down to revoked.
fn revoked_list() -> String {
    let mut text: serde_json::Value = serde_json::from_str(port_site::entry::SHIPPED_LIST).unwrap();
    text["entries"][0]["entry"]["state"] = json!("revoked");
    serde_json::to_string(&text).unwrap()
}

/// A listener planned the way the product plans its own: the shipped
/// example settings read from a folder, as the gateway's main reads them,
/// and [`Setup::reading`] over the three shipped texts. Nothing of the reach,
/// the origins map, the pins or the bindings is built here: the laws see
/// every request travel over what the program itself loads. What the rig
/// exchanges is the wire to the provider alone: the supplier resolves to
/// the fake at [`addr`], and with it the minter and the exchanger, which
/// carry the factory's App to the shipped api host. Its client a is
/// acme-web (acme/web).
pub(super) async fn start_shipped(addr: SocketAddr) -> Running {
    start_shipped_held(addr, true, None).await
}

/// [`start_shipped`] with the fake behind it, which answers by `goes`.
pub(super) async fn shipped_over(goes: Goes) -> (Fake, Running) {
    let sup = fake("supplier", github(goes)).await;
    let run = start_shipped(sup.addr).await;
    (sup, run)
}

/// The same listener, with the api host held in the factory's own list
/// as a plain host: a none ask then comes through the destination and
/// stands before the gateway's class check.
async fn start_shipped_plain_api(addr: SocketAddr) -> Running {
    start_shipped_held(addr, false, None).await
}

/// As [`start_shipped`], with the listener's operations exchanged before
/// it serves: a law whose body is judged against names its own entry
/// names — a fixture naming one mutation alone — writes the map itself.
/// None keeps what the shipped entry reads.
pub(super) async fn start_shipped_with(
    addr: SocketAddr,
    operations: Option<Arc<BTreeMap<String, String>>>,
) -> Running {
    start_shipped_held(addr, true, operations).await
}

async fn start_shipped_held(
    addr: SocketAddr,
    api_held: bool,
    operations: Option<Arc<BTreeMap<String, String>>>,
) -> Running {
    let list = shipped()
        .origins
        .iter()
        .map(|o| {
            (
                o.host.clone(),
                if o.id == "api" {
                    api_held
                } else {
                    o.credential
                },
            )
        })
        .chain(std::iter::once((ELSEWHERE.to_owned(), false)))
        .collect();
    start_shipped_as(
        addr,
        port_site::entry::SHIPPED_LIST,
        Some(list),
        &[],
        operations,
    )
    .await
}

/// The shipped example settings, copied to `conf` and read there as a
/// host reads its own.
pub(super) fn shipped_settings(conf: &Path) -> settings::Settings {
    testing::copy_example(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        conf,
        settings::adapter_cert_set,
    );
    // The folder holds acme-web's own instance env, its repository written
    // as a host writes it, and the listener's certificate beside the file.
    let env = conf.join("factories/acme-web/instance.env");
    std::fs::write(
        &env,
        std::fs::read_to_string(&env)
            .expect("the example instance env")
            .replace("example-org/acme-web", "acme/web"),
    )
    .expect("the instance env stands");
    // A workshop on plain http, as the guide sets one up, and the pool with a
    // model server that its model is of.
    let toml = industry_toml(conf);
    let text = std::fs::read_to_string(&toml).expect("the example settings");
    let served = text.replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    assert_ne!(served, text, "the example's pool");
    let workshop = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
                    model = \"qwen3.8-flash-next\"\npool = \"main\"\n\
                    url = \"http://industry.tehas\"\n";
    std::fs::write(&toml, served + workshop).expect("the settings stand");
    std::fs::write(
        conf.join("factories/acme-web/millwright.env"),
        "MW_FACTORY=acme-web\n",
    )
    .expect("the millwright env stands");
    settings::load(conf).expect("the shipped example settings read for the laws")
}

/// Where the code host of the shipped entry has its repositories.
pub(super) fn code_host_root() -> String {
    use port_site::entry;
    entry::adapter(
        entry::SHIPPED_LIST,
        entry::SHIPPED_PIN,
        entry::SHIPPED_WORLD,
    )
    .unwrap()
    .git_root
    .unwrap()
}

/// Industry's own file of the settings in `conf`, the one toml at their top.
pub(super) fn industry_toml(conf: &Path) -> PathBuf {
    let files = std::fs::read_dir(conf).expect("the settings' folder");
    let mut paths = files.map(|file| file.expect("one of its files").path());
    let toml = paths.find(|path| path.extension().is_some_and(|e| e == "toml"));
    toml.expect("industry's file")
}

/// `[workshop] factories` of the settings in `conf` written to name `shown`.
pub(super) fn show(conf: &Path, shown: &[&str]) {
    let toml = industry_toml(conf);
    let text = std::fs::read_to_string(&toml).expect("the settings stand");
    let (before, rest) = text
        .split_once("\n[workshop]\n")
        .expect("the workshop of the laws");
    let lines = rest.lines().map(|line| match line {
        l if l.starts_with("factories = ") => format!("factories = {shown:?}\n"),
        l => format!("{l}\n"),
    });
    let text = format!("{before}\n[workshop]\n{}", lines.collect::<String>());
    std::fs::write(&toml, text).expect("the settings are written");
}

/// The `[[skills]]` of the settings in `conf` written to name `repos`, and no
/// other, after all else in the file.
pub(super) fn have_read(conf: &Path, repos: &[&str]) {
    let toml = industry_toml(conf);
    let text = std::fs::read_to_string(&toml).expect("the settings stand");
    let (before, _) = text.split_once("\n[[skills]]\n").unwrap_or((&text, ""));
    let skills = repos
        .iter()
        .map(|repo| format!("\n[[skills]]\nrepo = {repo:?}\nref = \"v1.0.0\"\n"));
    let text = format!("{before}{}", skills.collect::<String>());
    std::fs::write(&toml, text).expect("the settings are written");
}

/// A factory `name` on `repo` added to the settings in `conf`, made as
/// acme-web is.
pub(super) fn add_factory(conf: &Path, name: &str, repo: &str) {
    let (from, to) = (
        conf.join("factories/acme-web"),
        conf.join("factories").join(name),
    );
    std::fs::create_dir(&to).expect("the factory's folder");
    for entry in std::fs::read_dir(from).expect("acme-web's folder") {
        let entry = entry.expect("one of its files");
        let text = std::fs::read_to_string(entry.path()).expect("it reads");
        let text = text.replace("acme/web", repo).replace("acme-web", name);
        // A pin is one factory's alone.
        let lines = text.lines().filter(|l| !l.starts_with("adapter_spki"));
        let text: String = lines.map(|l| format!("{l}\n")).collect();
        std::fs::write(to.join(entry.file_name()), text).expect("it is written");
    }
}

/// As [`start_shipped`], with the entry read from the text `entry`, the
/// factory's own `adapter_origins` as `list` holds them, and the rows
/// file holding `rows`, as (client letter, row id, repository).
pub(super) async fn start_shipped_as(
    addr: SocketAddr,
    entry: &str,
    list: Option<BTreeMap<String, bool>>,
    rows: &[(&str, &str, &str)],
    operations: Option<Arc<BTreeMap<String, String>>>,
) -> Running {
    start_shipped_at(addr, None, entry, list, rows, operations).await
}

/// As [`start_shipped_as`], with the App's sign-in client the plan makes of
/// the settings and their secrets, at the web root `web`, where a law names
/// one. None has no such secrets.
pub(super) async fn start_shipped_at(
    addr: SocketAddr,
    web: Option<&str>,
    entry: &str,
    list: Option<BTreeMap<String, bool>>,
    rows: &[(&str, &str, &str)],
    operations: Option<Arc<BTreeMap<String, String>>>,
) -> Running {
    start_shipped_saying(addr, web, entry, list, rows, operations, |_| {}).await
}

/// As [`start_shipped_at`], with a `[[skills]]` entry in the settings for each
/// of `skills`: repositories whose files the host reads.
pub(super) async fn start_shipped_reading(
    addr: SocketAddr,
    web: Option<&str>,
    entry: &str,
    list: Option<BTreeMap<String, bool>>,
    rows: &[(&str, &str, &str)],
    operations: Option<Arc<BTreeMap<String, String>>>,
    skills: &[&str],
) -> Running {
    let say = |conf: &Path| have_read(conf, skills);
    start_shipped_saying(addr, web, entry, list, rows, operations, say).await
}

/// As [`start_shipped_at`], with what `say` changes in the settings' folder
/// before they are read. The folder is `settings` beside the rows file, and
/// the listener runs with it.
pub(super) async fn start_shipped_saying(
    addr: SocketAddr,
    web: Option<&str>,
    entry: &str,
    list: Option<BTreeMap<String, bool>>,
    rows: &[(&str, &str, &str)],
    operations: Option<Arc<BTreeMap<String, String>>>,
    say: impl FnOnce(&Path),
) -> Running {
    start_shipped_shown(addr, web, entry, list, rows, operations, (say, None)).await
}

/// As [`start_shipped_saying`], with `shown` in place of what the settings
/// give the rows, where a law names one.
pub(super) async fn start_shipped_shown(
    addr: SocketAddr,
    web: Option<&str>,
    entry: &str,
    list: Option<BTreeMap<String, bool>>,
    rows: &[(&str, &str, &str)],
    operations: Option<Arc<BTreeMap<String, String>>>,
    (say, shown): (impl FnOnce(&Path), Option<Shown>),
) -> Running {
    let dir = testing::TestDir::new("gateway-adapter-shipped");
    let conf = dir.path().join("settings");
    shipped_settings(&conf);
    say(&conf);
    // In the folder too: the listener reads it again while it runs.
    super::rows_laws::settle(&conf, &[pin_of("a")], list.as_ref());
    let mut settings = settings::load(&conf).expect("the settings of the law read");
    let gateway = settings.gateway.as_mut().expect("the example gateway");
    gateway.adapter_listen = Some("127.0.0.1:0".parse().unwrap());
    gateway.adapter_cert = Some(fixture("server.pem"));
    gateway.adapter_cert_key = Some(fixture("server.key"));
    let factory = &settings.factories["acme-web"];
    assert_eq!(factory.adapter_spki, [pin_of("a")]);
    assert_eq!(factory.adapter_origins, list);
    let secret = |name: &str| match name {
        settings::ADAPTER_CLIENT_ID => web.map(|_| CLIENT_ID.to_owned()),
        settings::ADAPTER_CLIENT_SECRET => web.map(|_| CLIENT_SECRET.to_owned()),
        _ => None,
    };
    let mut setup = Setup::reading(
        &settings,
        secret,
        entry,
        port_site::entry::SHIPPED_PIN,
        port_site::entry::SHIPPED_WORLD,
    )
    .expect("the listener plans from the shipped entry");
    let file = dir.path().join("rows.json");
    write_rows(&file, rows, &[]);
    setup.rows = Some(file);
    setup.app = Some(app());
    let client = setup.client.take();
    // The minter is the one the plan makes, of the settings it is given.
    let mut ready = setup
        .with_settings(&settings, &conf, Some(SETTINGS_REPO.to_owned()))
        .ready(&dir.path().join("records.jsonl"))
        .expect("the listener is ready");
    ready.supplier = Arc::new(supplier_at(addr));
    if let Some(shown) = shown {
        let minter = Arc::try_unwrap(ready.minter).ok().expect("the one minter");
        let minter = minter.with_settings(Some(SETTINGS_REPO.to_owned()), shown);
        ready.minter = Arc::new(minter);
    }
    if let Some(web) = web {
        let holder = Arc::new(Holder::new(None, client));
        ready.signin = Arc::new(Exchanger::new(holder, web, &shipped_api()));
    }
    if let Some(operations) = operations {
        ready.operations = Some(operations);
    }
    let records = ready.records.clone();
    let live = Arc::clone(&ready.live);
    let folder = dir.path().to_path_buf();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let local = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    Running {
        addr: local,
        records,
        live,
        dir: folder,
        _dir: dir,
    }
}

/// One whole read of a version 2 factory: the request enters the real
/// listener, stands on a row of the shipped entry's reach, mints with the
/// factory's App and leaves for the wire with the factory's token alone.
#[tokio::test]
async fn a_version_two_read_of_a_factory_walks_the_shipped_entry_to_the_wire() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let api = shipped_api();
    let target = format!(
        "{api}{}",
        shipped_row_path("identity.account_by_login").replace("{who}", "octocat")
    );
    let got = send_a(&run, &adapter_v2(&target, "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "one request left for the wire");
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token of that factory, and nothing of its own"
    );
    assert_eq!(out[0].header("host"), Some(api.as_bytes()));
}

/// The shipped entry reaches the users it names by its rows and the own
/// project by its root: a path that stands on neither row nor root is
/// refused and nothing leaves the gateway. Each path below stands on
/// neither: another owner's project, another project, a project whose
/// name only begins with ours, a barred word right after the root, an
/// escaped slash, a dot segment, an account path of the user's own
/// shape, and a query key that names a project.
#[tokio::test]
async fn a_path_no_row_of_the_shipped_entry_names_is_refused_and_nothing_leaves() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let api = shipped_api();
    let own = own_project();
    let barred = shipped_barred_word();
    // The three off-project asks derive from the read root itself, the
    // way the instance's own words do: another owner, another project,
    // and a name that only begins with ours. A derived word that came
    // out equal to the own one would ask the own project and pass for
    // the wrong reason, so each is named unlike ours before it is asked.
    let other_owner = own.replace("acme", "other");
    let other_project = own.replace("/web", "/other");
    let begins_ours = format!("{own}two");
    assert_ne!(other_owner, own, "another owner is not ours");
    assert_ne!(other_project, own, "another project is not ours");
    assert_ne!(begins_ours, own, "a name beginning with ours is not ours");
    for target in [
        format!("{api}{other_owner}/issues"),
        format!("{api}{other_project}/issues"),
        format!("{api}{begins_ours}/issues"),
        format!("{api}{own}/{barred}/x"),
        format!("{api}/users/octocat/repos"),
        format!("{api}{own}/issues?repo=beta/other"),
    ] {
        let got = send_a(&run, &adapter_v2(&target, "read", FAR)).await;
        assert_eq!(status_of(&got), 403, "{target}: {got}");
        assert_eq!(
            header_of(&got, UPSTREAM_ERROR),
            Some("repository"),
            "{target}"
        );
        assert!(
            sup.got.lock().unwrap().is_empty(),
            "{target}: nothing minted or sent"
        );
    }
    // The escaped slash and the dot segment die at the gate's own path
    // rules, before any reach is asked: the refusal is the gate's word
    // and the gate's status, and nothing leaves either way.
    for target in [format!("{api}{own}/x%2Fy"), format!("{api}{own}/./x")] {
        let got = send_a(&run, &adapter_v2(&target, "read", FAR)).await;
        assert_eq!(status_of(&got), 400, "{target}: {got}");
        assert_eq!(
            header_of(&got, UPSTREAM_ERROR),
            Some("protocol"),
            "{target}"
        );
        assert!(
            sup.got.lock().unwrap().is_empty(),
            "{target}: nothing minted or sent"
        );
    }
}

/// The issues and the pulls of the own project stand on the root: the
/// reads and the write go out with the factory's minted token, the root
/// saying where the call may go and the token what it may do.
#[tokio::test]
async fn the_issues_and_the_pulls_of_the_own_project_go_out_with_the_minted_token() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let api = shipped_api();
    let own = own_project();
    for text in [
        adapter_v2(&format!("{api}{own}/issues"), "read", FAR),
        request_v2(
            "POST",
            "adapter",
            &format!("{api}{own}/issues"),
            "Tehas-Scope: read\r\n",
            "{\"title\":\"a folder called repos\"}",
            FAR,
        ),
        adapter_v2(&format!("{api}{own}/pulls"), "read", FAR),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 200, "{got}");
    }
    let out = forwarded(&sup);
    assert_eq!(out.len(), 3, "three requests left for the wire");
    assert_eq!(out[0].method, "GET");
    assert_eq!(out[0].target, format!("{own}/issues"));
    assert_eq!(out[1].method, "POST");
    assert_eq!(out[1].target, format!("{own}/issues"));
    assert_eq!(out[2].method, "GET");
    assert_eq!(out[2].target, format!("{own}/pulls"));
    for got in &out {
        assert_eq!(
            got.header("authorization"),
            Some(format!("Bearer {MINTED}1").as_bytes()),
            "the one minted token of that factory, and nothing of its own"
        );
    }
    assert_eq!(
        mints(&sup).len(),
        1,
        "the one kept mint stands for the three"
    );
}

/// The installation read of the own project stands on the root: it goes
/// out with the factory's minted token, never the App's own assertion —
/// the record behind a factory is the App's to take, and the factory
/// reaches it only as the host of its own project.
#[tokio::test]
async fn the_installation_read_of_the_own_project_carries_the_minted_token_never_the_assertion() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let target = format!("{}{}/installation", shipped_api(), own_project());
    let got = send_a(&run, &adapter_v2(&target, "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "one request left for the wire");
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token of that factory, and nothing of its own"
    );
}

/// The gateway judges the place and GitHub the right: the plain address
/// of the own repository stands on the root, so even the deleting of it
/// goes out with the factory's minted token alone — whether that token
/// may delete the repository is the supplier's answer, not the
/// listener's refusal.
#[tokio::test]
async fn the_deleting_of_the_own_repository_goes_out_with_the_minted_token_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let target = format!("{}{}", shipped_api(), own_project());
    let got = send_a(
        &run,
        &request_v2(
            "DELETE",
            "adapter",
            &target,
            "Tehas-Scope: read\r\n",
            "",
            FAR,
        ),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "one request left for the wire");
    assert_eq!(out[0].method, "DELETE");
    assert_eq!(out[0].target, own_project());
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token of that factory, and nothing of its own"
    );
}

/// The root opens to the factory's class, and to a person from a row of
/// the workshop, for the methods a person is served. The same own path
/// asked as a person by a factory's certificate, with such a method's name
/// and without, and as none, asked of a list that keeps that host plain, is
/// refused and nothing leaves.
#[tokio::test]
async fn the_root_of_the_own_project_reaches_neither_a_factorys_person_nor_none() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let api = shipped_api();
    let target = format!("{api}{}/issues", own_project());
    for named in ["", "Tehas-Port-Method: ticket-writes.edit\r\n"] {
        let got = send_a(
            &run,
            &request_v2(
                "GET",
                "person",
                &target,
                &format!("Authorization: Bearer {USER_TOKEN}\r\n{named}"),
                "",
                FAR,
            ),
        )
        .await;
        assert_eq!(status_of(&got), 503, "{named}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(gate::NOT_SERVED));
        assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
    }
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped_plain_api(sup.addr).await;
    let got = send_a(&run, &request_v2("GET", "none", &target, "", "", FAR)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(gate::NOT_SERVED));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

/// A folder file of the own project walks the shipped root to the wire:
/// the contents path of a folder called repos stands on the root, mints
/// with the factory's App and leaves with its token alone, as the host
/// of the entry reads the same file at home.
#[tokio::test]
async fn a_folder_of_the_own_project_walks_the_shipped_root_to_the_wire() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let api = shipped_api();
    let target = format!(
        "{api}{}/contents/src/{}/x",
        own_project(),
        shipped_barred_word()
    );
    let got = send_a(&run, &adapter_v2(&target, "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "one request left for the wire");
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token of that factory, and nothing of its own"
    );
    assert_eq!(out[0].header("host"), Some(api.as_bytes()));
}

/// A row is filled on the factory's one repository: the same path under
/// another factory's project stands on no row, and nothing leaves.
#[tokio::test]
async fn a_project_of_another_factory_is_not_a_row_and_leaves_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let target = format!("{API}{}", repo_path("beta/web", "/issues?state=open"));
    let got = send_a(&run, &adapter_v2(&target, "read", FAR)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("repository"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

/// A row of a credential call stays closed to a factory: the entry's
/// list of installations belongs to the app's class, stands on no row
/// of the factory's and on no root, and answers no factory read; the
/// installation record of the own project is a plain word past the
/// root and stands there, so this asks the list. Nothing leaves.
#[tokio::test]
async fn a_credential_row_of_the_shipped_entry_stays_closed_to_a_factory() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let target = format!(
        "{}{}",
        shipped_api(),
        shipped_path_ending_in("/installations")
    );
    let got = send_a(&run, &adapter_v2(&target, "read", FAR)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

/// The factory's own list lets a host through without the credential
/// that the entry names no origin for, asked of the none class so no
/// mint is asked first: the map through the entry's origins reaches
/// nothing for it, and it is refused.
#[tokio::test]
async fn a_host_the_entry_does_not_name_is_refused_and_nothing_leaves() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped(sup.addr).await;
    let got = send_a(
        &run,
        &request_v2(
            "GET",
            "none",
            &format!("{ELSEWHERE}/users/octocat"),
            "",
            "",
            FAR,
        ),
    )
    .await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(gate::NOT_SERVED));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

/// The product's Setup is the first caller of the reader: a whole host's
/// settings stand a listener that plans from the entry, never on a quiet
/// absence of the table.
#[tokio::test]
async fn the_listener_of_a_whole_host_never_stands_without_the_entry() {
    let (repo, _keep) = settings_repo(
        "[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480/\"\nrecords = \"/var/lib/industry/gateway.jsonl\"\n",
    );
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("the settings pass: {:?}", p.0));
    let setup = Setup::of(&s, |_| None).expect("the whole host reads the shipped entry");
    assert!(
        setup.table.is_some(),
        "the listener plans from the entry's table"
    );
    assert!(
        setup.entry_origins.is_some(),
        "and maps the hosts it is asked for through the entry's origins"
    );
}

/// An entry the reader refuses stops the listener with the reader's own
/// reason in its error: the host comes up, or it says why it cannot.
#[tokio::test]
async fn an_entry_the_reader_refuses_stops_the_listener_with_its_reason() {
    let (repo, _keep) = settings_repo(
        "[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480/\"\nrecords = \"/var/lib/industry/gateway.jsonl\"\n",
    );
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("the settings pass: {:?}", p.0));
    let why = Setup::reading(
        &s,
        |_| None,
        &revoked_list(),
        port_site::entry::SHIPPED_PIN,
        port_site::entry::SHIPPED_WORLD,
    )
    .err()
    .expect("a revoked entry stops the listener");
    assert!(why.contains("not vetted"), "{why}");
}
