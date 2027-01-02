//! The batch millwright acts as the industry's app.

use std::collections::BTreeMap;
use std::io;
use std::num::NonZeroU64;
use std::sync::Arc;

use industry::millwright::{act_as, factories};
use port_site::testing::{ById, Hosts};
use provision::Output;
use settings::{Decides, Millwright};
use tehas_ports::fake::{FACTORY, FACTORY_ID, FakeSite, Fault, Faulty, IdentityOp, Op, World};
use tehas_ports::{AccountKind, BoardAsk, Depth, Site, Standing, TicketKey};

fn decides(repo: &str) -> Decides {
    Decides {
        repo: repo.to_owned(),
        allowed: vec!["alice".to_owned()],
    }
}

fn millwright() -> Millwright {
    Millwright {
        model: "m".to_owned(),
        pool: "main".to_owned(),
        tickets: "t".into(),
        factories: BTreeMap::from([
            ("web".to_owned(), decides("acme/web")),
            ("api".to_owned(), decides("acme/api")),
        ]),
    }
}

/// The test host of the first factory's repository, whose fake site's own
/// account is `factory`.
fn hosts(w: &World) -> Hosts {
    Hosts::of(&[("acme/api", Arc::new(FakeSite::new(w)))])
}

/// The App's login is the bot account `Identity::me` answers, read through
/// the adapter as the batch run's actor (I4 slice 21), and every factory
/// without an App of its own posts as it.
#[tokio::test(flavor = "current_thread")]
async fn millwright_runs_when_bot_is_me() {
    let w = World::new().named("acme/api");
    let a = act_as(&hosts(&w).sites(), &millwright()).await.unwrap();
    assert_eq!(a.me, "factory[bot]");
    let fs = factories(&millwright(), &a.me);
    assert_eq!(fs.len(), 2);
    for f in &fs {
        assert_eq!(f.bot, a.me);
        assert_eq!(f.me, a.me);
    }
    // One read, no write: no token of the run's own.
    assert!(w.wrote().is_empty());
}

/// On a host that tells the App's own account by the id each call names, as
/// a real one does, the run's reads know millwright's own comment: the id
/// the run read at its start is its sites' (tehas-app/tehas-industry#3114).
#[tokio::test(flavor = "current_thread")]
async fn the_runs_sites_know_the_apps_own_comments() {
    let site = |kind| -> Arc<dyn Site> {
        let w = World::new()
            .named("acme/api")
            .with_account(FACTORY, kind, Standing::Write)
            .ticket(7, |t| t.title("parked").comment(FACTORY, "a decision"));
        Arc::new(FakeSite::new(&w))
    };
    let row = ById {
        id: FACTORY_ID,
        named: site(AccountKind::Ours),
        unnamed: site(AccountKind::Bot),
    };
    let hosts = Hosts::by_id(&[("acme/api", row)], None);
    let sites = hosts.sites();
    let author = || async {
        port_site::pass::blocking(
            &sites.site("acme/api").unwrap(),
            port_site::callers::MILLWRIGHT,
            |h| {
                let key = TicketKey::Number(NonZeroU64::new(7).unwrap());
                let item = h
                    .board(&millwright::BATCH)?
                    .work_item(&key, &BoardAsk::new(Depth::All))?;
                Ok(item.ticket_comments().items[0].author.clone())
            },
        )
        .await
        .unwrap()
    };
    let a = act_as(&sites, &millwright()).await.unwrap();
    let f = factories(&millwright(), &a.me).remove(0);
    assert!(f.is_me(author().await.as_ref()), "{:?}", author().await);
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_read_of_the_apps_account_stops_the_run() {
    let w = World::new().named("acme/api");
    let faulty: Arc<dyn Site> =
        Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::Identity(IdentityOp::Me), Fault::Timeout));
    let hosts = Hosts::of(&[("acme/api", faulty)]);
    assert!(matches!(
        act_as(&hosts.sites(), &millwright()).await,
        Err(industry::millwright::Stop::Failed(_))
    ));
}

#[tokio::test(flavor = "current_thread")]
async fn millwright_with_no_factory_is_a_setting_missing() {
    let w = World::new().named("acme/api");
    let none = Millwright {
        factories: BTreeMap::new(),
        ..millwright()
    };
    assert!(matches!(
        act_as(&hosts(&w).sites(), &none).await,
        Err(industry::millwright::Stop::Settings(_))
    ));
    assert_eq!(w.sent(), 0);
}

/// The example settings with acme-web at `tag`.
fn at_tag(tag: &str) -> settings::Settings {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = testing::TestDir::new("millwright-example");
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::copy_example(&root, &dir, settings::adapter_cert_set);
    let mut s = settings::load(&dir).unwrap();
    s.factories.get_mut("acme-web").unwrap().tag = tag.to_owned();
    s
}

/// Millwright does not act on a factory industry does not manage: one on a
/// tehas older than `factory_api::LOWEST`.
#[test]
fn a_factory_on_a_tehas_older_than_lowest_is_skipped_with_one_line() {
    let line = industry::millwright::skipped(&at_tag("v0.37.0"), "acme-web").unwrap();
    assert_eq!(
        line,
        "acme-web: skipped: tehas v0.37.0 is older than v2.0.0-rc.1, the lowest release \
         industry manages; set the factory's tag to v2.0.0-rc.1 or later; upgrade the factory"
    );
    for tag in [
        "v1.0.0",
        "v1.2.0-beta.2",
        "v1.99.0",
        "v2.0.0-alpha.1",
        "v2.0.0-beta.1",
    ] {
        assert!(
            industry::millwright::skipped(&at_tag(tag), "acme-web").is_some(),
            "{tag}"
        );
    }
}

#[test]
fn a_factory_at_lowest_or_on_a_branch_is_trusted() {
    // The 2.0.0 prereleases order by stage, then by number, so the floor,
    // v2.0.0-rc.1, takes rc.1 and the later ones.
    for tag in [
        "v2.0.0-rc.1",
        "v2.0.0-rc.2",
        "v2.0.0",
        "v2.1.0",
        "main",
        "one-github-app",
    ] {
        assert_eq!(
            industry::millwright::skipped(&at_tag(tag), "acme-web"),
            None,
            "{tag}"
        );
    }
}

fn answered(status: i32, stdout: &str, stderr: &str) -> io::Result<Output> {
    Ok(Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
        stderr_bytes: 0,
    })
}

fn api_with(features: &[&str]) -> String {
    serde_json::json!({"api": 1, "tehas": "v0.30.2", "repo": "acme/web", "features": features})
        .to_string()
}

/// A factory that gives one answer to `tehas api --json`.
struct Says(String);

impl factory_api::factory::Backend for Says {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        assert_eq!((factory, args[0].as_str()), ("web", "api"));
        answered(0, &self.0, "")
    }

    async fn refresh(&self, _: &str, _: u64) -> io::Result<Output> {
        panic!("no refresh is asked")
    }
}

/// What the run goes by at a factory is what the factory itself said just now.
#[tokio::test]
async fn a_run_takes_from_the_factory_whether_it_needs_a_spec_block() {
    use industry::millwright::ask_can_start;

    let mut web = factories(&millwright(), "app[bot]")
        .into_iter()
        .find(|f| f.project == "web")
        .unwrap();
    assert!(!web.needs_spec);
    let mut lean = factory_api::NEEDED.to_vec();
    lean.push(factory_api::LEAN);
    ask_can_start(&Says(api_with(&lean)), &mut web)
        .await
        .unwrap();
    assert!(web.needs_spec);
    ask_can_start(&Says(api_with(&factory_api::NEEDED)), &mut web)
        .await
        .unwrap();
    assert!(!web.needs_spec);
    assert!(
        ask_can_start(&Says("no json".to_owned()), &mut web)
            .await
            .is_err()
    );
}

/// Every start is the factory's `tehas start` (#819): millwright starts work
/// only where the factory's api lists `host-start` with the rest of
/// `NEEDED`. A factory without it, or an answer that does not read, starts
/// nothing, and no label stands in.
#[test]
fn a_start_needs_host_start_in_the_factory_s_api() {
    use industry::millwright::can_start;

    assert_eq!(
        can_start(answered(0, &api_with(&factory_api::NEEDED), "")),
        Ok(false)
    );
    // A factory of tehas 2.4 starts an issue by its spec block alone.
    let mut lean = factory_api::NEEDED.to_vec();
    lean.push(factory_api::LEAN);
    assert_eq!(can_start(answered(0, &api_with(&lean), "")), Ok(true));
    let without: Vec<&str> = factory_api::NEEDED
        .into_iter()
        .filter(|f| *f != factory_api::HOST_START)
        .collect();
    assert_eq!(
        can_start(answered(0, &api_with(&without), "")),
        Err("tehas api: the factory lacks \"host-start\"".to_owned())
    );
    // A feature of a similar name is not the feature.
    let mut similar = without.clone();
    similar.push("host-start-later");
    assert!(can_start(answered(0, &api_with(&similar), "")).is_err());

    let unread = [
        can_start(Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "no answer in time",
        ))),
        can_start(answered(1, "", "boom")),
        can_start(answered(0, "not json", "")),
        can_start(answered(
            0,
            &api_with(&factory_api::NEEDED).replace(r#""api":1"#, r#""api":2"#),
            "",
        )),
        can_start(Ok(Output {
            status: None,
            stdout: Vec::new(),
            stderr: String::new(),
            stderr_bytes: 0,
        })),
    ];
    for e in unread {
        let e = e.unwrap_err();
        assert!(e.starts_with("tehas api: "), "{e}");
    }
}

/// Only an answer that records the host's approval of the issue asked for
/// is a start.
#[test]
fn a_host_start_is_taken_only_from_an_answer_that_records_it() {
    use industry::millwright::started;
    use millwright::NotStarted::{Refused, Unknown};

    let ok = r#"{"api": 1, "issue": 7, "approval": {"at": "2026-11-14T10:00:00Z", "by": "host", "how": "host", "body_sha256": "a", "title_sha256": "b"}, "cleared": false}"#;
    assert_eq!(started(answered(0, ok, ""), 7), Ok(()));

    let e = started(answered(0, ok, ""), 8).unwrap_err();
    assert!(e.to_string().contains("no host approval of #8"), "{e}");
    assert!(matches!(e, Unknown(_)), "{e:?}");
    let e = started(answered(1, "", "#7 is closed"), 7).unwrap_err();
    assert_eq!(
        e,
        Refused("tehas start 7: refused: it said \"#7 is closed\"".into())
    );
    let e = started(answered(78, "", "TEHAS_REPO unset"), 7).unwrap_err();
    assert_eq!(
        e,
        Refused("tehas start 7: exit 78: it said \"TEHAS_REPO unset\"".into())
    );
    let e = started(answered(0, "approved #7", ""), 7).unwrap_err();
    assert!(e.to_string().starts_with("tehas start 7: "), "{e}");
    assert!(matches!(e, Unknown(_)), "{e:?}");
    let e = started(Err(io::Error::other("incus: gone")), 7).unwrap_err();
    assert_eq!(e, Unknown("tehas start 7: incus: gone".into()));
    // A command that a signal ended may have recorded it before.
    let mut ended = answered(0, "", "").unwrap();
    ended.status = None;
    assert!(matches!(started(Ok(ended), 7), Err(Unknown(_))));
}

/// `tehas start` reads the issue with `gh`, which in a factory is the shim
/// on the login `PATH`, so the command gets that `PATH` and the user's
/// `HOME`, as the refresh ask does.
#[test]
fn incus_runs_tehas_start_as_the_factory_s_user() {
    let i = provision::Incus {
        user: "tehas".to_owned(),
        project: None,
    };
    assert_eq!(
        i.start_args("acme-web", 7).unwrap(),
        [
            "exec",
            "acme-web",
            "--cwd",
            "/home/tehas",
            "--",
            "/usr/sbin/runuser",
            "-u",
            "tehas",
            "--",
            "env",
            "HOME=/home/tehas",
            "PATH=/home/tehas/tehas/shim:/home/tehas/tehas/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
            "/home/tehas/tehas/bin/tehas",
            "start",
            "7",
            "--json",
        ]
    );
    assert_eq!(i.start_args("acme-web", 0), None);
    assert_eq!(i.start_args("acme-web", factory_api::ISSUE_MAX + 1), None);
}

#[test]
fn the_gateway_key_reads_from_the_secrets_grammar() {
    let key = settings::gateway_key_env(settings::MILLWRIGHT);
    let read = |text: &str| settings::envfile::value_of(text, &key).filter(|v| !v.is_empty());
    assert_eq!(
        read(&format!("export {key}=plain\n")).as_deref(),
        Some("plain")
    );
    assert_eq!(
        read(&format!("{key}=\"double\"\n")).as_deref(),
        Some("double")
    );
    assert_eq!(
        read(&format!("{key}='single'\n")).as_deref(),
        Some("single")
    );
    assert_eq!(
        read(&format!("{key}=first\nOTHER=x\nexport {key}='last'\n")).as_deref(),
        Some("last")
    );
    assert_eq!(read(&format!("{key}=set\n{key}=\n")), None);
    assert_eq!(read("OTHER=x\n"), None);
}
