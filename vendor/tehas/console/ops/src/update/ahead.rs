//! Whether the industry before this host can serve the version an update goes
//! to, asked before anything is switched. An industry passes on the questions
//! of the factory release it holds the adapter of, and refuses any other, so a
//! factory that goes ahead of it reads nothing.
//!
//! The industry names that release and the sum of its list of questions in the
//! answer the adapter host already asks it for. A list only grows: a release
//! serves every one before it. An industry that says neither stops nothing.

use super::release::{older, tag_ok};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tehas_adapter_api::credential::AdapterCredentials;
use tehas_adapter_api::operator;
use tehas_adapter_api::sockets::Socket;
use tehas_adapter_api::stamp::Stamped;
use tehas_core::features::{env_lookup, ADAPTER_OPERATIONS};
use tehas_core::{sum, time};
use tehas_ports::{At, Credentials, Knows};

/// How long the question may take.
const LIMIT: Duration = Duration::from_secs(30);

/// What the industry of this host knows; None without an industry, and where
/// it does not say.
fn knows() -> Option<Knows> {
    if !crate::github::names_upstream() {
        return None;
    }
    crate::github::give_the_process_the_adapter_socket();
    let dir = operator::sock_dir(&env_lookup).ok()?;
    let keys = Stamped::of(Socket::Console, &env_lookup, crate::github::law_resolve())?;
    AdapterCredentials::new(&dir, Socket::Console, Arc::new(keys), None)
        .until(At::new(time::now() + LIMIT.as_secs() as i64))
        .app()
        .ok()?
        .knows
}

/// The sum of the list of questions of the release unpacked at `tree`.
fn list_of(tree: &Path) -> Option<String> {
    let list = fs::read(tree.join("libexec").join(ADAPTER_OPERATIONS)).ok()?;
    Some(sum::sha256_hex(&list))
}

/// The release the industry knows, where that is older than `target` and its
/// list is not the one of `list`.
fn behind<'a>(target: &str, knows: &'a Knows, list: Option<&str>) -> Option<&'a str> {
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    let reads =
        tag_ok(&knows.release) && knows.operations.len() == 64 && knows.operations.bytes().all(hex);
    let serves = list == Some(knows.operations.as_str()) || !older(&knows.release, target);
    (reads && !serves).then_some(knows.release.as_str())
}

/// Whether going from `from` to `target` asks nothing of the industry: the way
/// back is always open.
fn back(from: &str, target: &str) -> bool {
    tag_ok(from) && !older(from, target)
}

/// Why the update from `from` to the release unpacked at `tree` stops. A tree
/// with no list is not whole, which is another check's to say.
pub(super) fn refusal(from: &str, target: &str, tree: &Path) -> Option<String> {
    if back(from, target) {
        return None;
    }
    let list = list_of(tree)?;
    let knows = knows()?;
    let release = behind(target, &knows, Some(&list))?;
    Some(format!(
        "release: industry knows the questions of tehas {release} and not those of {target}: update industry first, then run this update again; nothing was switched"
    ))
}

/// What `--check` says of the same. It downloads nothing, so of a version that
/// is not on this host it can't tell whether its list is the one industry has.
pub(super) fn warning(from: &str, target: &str, tree: &Path) -> Option<String> {
    if back(from, target) {
        return None;
    }
    let list = list_of(tree);
    let knows = knows()?;
    let release = behind(target, &knows, list.as_deref())?;
    Some(match list {
        Some(_) => format!(
            "release: industry knows the questions of tehas {release} and not those of {target}: update industry first; until then the update stops before it switches"
        ),
        None => format!(
            "release: industry knows the questions of tehas {release}, and {target} is newer: update industry first; until then the update stops before it switches, unless {target} asks the same questions"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::{dir, Dir};
    use super::super::{release, Host, Mode, Plan};
    use super::*;
    use std::process::Command;
    use tehas_adapter_api::credential::{self as cred, Args, CredentialHost, Method};
    use tehas_adapter_api::frame::Item;
    use tehas_adapter_api::lend::Desk;
    use tehas_adapter_api::{serve, sockets};
    use tehas_ports::{fake, Account, AccountKind, Actor, AppFacts, Caller, Login, Outcome};
    use tehas_ports::{Realm, Site, APP_ANSWER};

    /// The list of questions of the target, and one of another release.
    const LIST: &str = "{\"a\":\"query a\"}\n";
    const OTHER: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    /// An adapter host whose industry says `knows`.
    struct Industry(Option<Knows>);

    impl CredentialHost for Industry {
        fn credential(
            &self,
            _: Socket,
            method: Method,
            _: &Args,
            _: Option<&str>,
            _: Option<At>,
            _: &Desk,
        ) -> Result<Item, Outcome> {
            assert_eq!(method, Method::App);
            tehas_core::outln!("the industry was asked");
            let bot = Account::new(Realm::CodeHost, Login::new("tehas-app"), AccountKind::Bot);
            let mut facts = AppFacts::new(bot, Vec::new(), Vec::new());
            facts.knows = self.0.clone();
            Ok(cred::end_app_whole(&facts))
        }
    }

    /// The update of the child's host to the version named, ended with its
    /// status.
    #[test]
    fn the_child_that_updates() {
        let Ok(home) = std::env::var("TEHAS_AHEAD_LAW") else {
            return;
        };
        let word = |name: &str| std::env::var(name).unwrap_or_default();
        let home = std::path::PathBuf::from(home);
        crate::github::set_law_resolver(|_| vec![std::net::Ipv4Addr::LOCALHOST.into()]);
        let said = word("TEHAS_AHEAD_ANSWER");
        if said != "silent" {
            let facts = tehas_ports::read_app(said.as_bytes(), "acme/web");
            let knows = facts.expect("the answer reads").knows;
            let world = fake::World::new();
            for (socket, listener) in sockets::bind(&home.join("s")).unwrap().into_bound() {
                let (world, knows) = (world.clone(), knows.clone());
                std::thread::spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let site = fake::FakeSite::new(&world);
                        let desk = Desk::new(Duration::from_secs(540));
                        let host = Industry(knows.clone());
                        serve::answer_credentials(stream, socket, &site, &desk, None, Some(&host));
                    }
                });
            }
        }
        let to = word("TEHAS_AHEAD_TO");
        let world = fake::World::new().release(&to, &[]);
        let site = |by: &Actor, _: &str, _| {
            fake::FakeSite::new(&world).code_host(by, Caller::new("update"))
        };
        let (image, from) = ("tehas/pi-rukas:uid1000".to_string(), String::new());
        let mut plan = Plan::default();
        if word("TEHAS_AHEAD_CHECK") == "1" {
            plan.mode = Mode::Check;
        }
        let rc = release::go(&site, &Host { home, image, from }, Some(&to), &mut plan);
        std::process::exit(rc.into());
    }

    /// The industry's answer about the app where it knows `knows`, a release
    /// and a sum; as an older industry gives it where that is empty.
    fn answer(knows: &str) -> String {
        let mut answer: serde_json::Value = serde_json::from_str(APP_ANSWER).unwrap();
        match knows.split_once(' ') {
            Some((release, operations)) => {
                answer["adapter"] =
                    serde_json::json!({"release": release, "operations": operations});
                answer.to_string()
            }
            None if knows.is_empty() => answer.to_string(),
            None => knows.to_string(),
        }
    }

    /// What an update came to: its status, its words, and what current names.
    struct Ended {
        rc: Option<i32>,
        said: String,
        current: String,
    }

    /// An update from `from` to `to`, both on the host, behind `upstream`
    /// whose industry says `knows`.
    fn update(upstream: &str, from: &str, to: &str, knows: &str, check: bool) -> Ended {
        update_of(upstream, from, to, knows, check, true)
    }

    fn update_of(
        upstream: &str,
        from: &str,
        to: &str,
        knows: &str,
        check: bool,
        here: bool,
    ) -> Ended {
        use std::os::unix::fs::{symlink, DirBuilderExt};
        let d: Dir = dir("ahead");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(d.0.join("s"))
            .unwrap();
        d.file(format!("versions/{from}/VERSION"), &format!("{from}\n"));
        symlink(format!("versions/{from}"), d.0.join("current")).unwrap();
        if here {
            d.file(format!("versions/{to}/VERSION"), &format!("{to}\n"));
            d.file(format!("versions/{to}/libexec/{ADAPTER_OPERATIONS}"), LIST);
            d.file(
                format!("versions/{to}/lib/config.sh"),
                "tehas_load() { :; }\ntehas_require_instance_settings() { :; }\n",
            );
        }
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "update::ahead::tests::the_child_that_updates",
                "--nocapture",
            ])
            .env("TEHAS_AHEAD_LAW", d.0.path())
            .env("TEHAS_AHEAD_TO", to)
            .env("TEHAS_AHEAD_ANSWER", answer(knows))
            .env("TEHAS_AHEAD_CHECK", if check { "1" } else { "0" })
            .env("TEHAS_HOME", d.0.path())
            .env("TEHAS_RELEASE_REPO", "")
            .env("TEHAS_REPO", "acme/widget")
            .env("TEHAS_ADAPTER_UPSTREAM", upstream)
            .env(
                "TEHAS_ADAPTER_UPSTREAM_CERT",
                "/etc/tehas/upstream/adapter.crt",
            )
            .env(
                "TEHAS_ADAPTER_UPSTREAM_CERT_KEY",
                "/etc/tehas/upstream/adapter.key",
            )
            .env("TEHAS_ADAPTER_SOCK_DIR", d.0.join("s"))
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
        let current = fs::read_link(d.0.join("current")).unwrap();
        Ended {
            rc: out.status.code(),
            said: said.concat(),
            current: current.file_name().unwrap().to_str().unwrap().to_string(),
        }
    }

    const UPSTREAM: &str = "https://adapter.example.org";
    const ASKED: &str = "the industry was asked";
    const FIRST: &str = "update industry first";

    fn same() -> String {
        sum::sha256_hex(LIST.as_bytes())
    }

    #[track_caller]
    fn went(e: &Ended, to: &str) {
        assert_eq!((e.rc, e.current.as_str()), (Some(0), to), "{}", e.said);
        assert!(!e.said.contains(FIRST), "{}", e.said);
    }

    /// The industry holds an older release with another list: nothing is
    /// switched, and the words name both releases and what to do.
    #[test]
    fn an_update_ahead_of_its_industry_stops_before_the_switch() {
        let e = update(
            UPSTREAM,
            "v2.3.0-beta.1",
            "v2.3.0",
            &format!("v2.3.0-beta.3 {OTHER}"),
            false,
        );
        assert_eq!(e.rc, Some(78), "{}", e.said);
        assert_eq!(e.current, "v2.3.0-beta.1");
        assert!(
            e.said.contains("industry knows the questions of tehas v2.3.0-beta.3 and not those of v2.3.0: update industry first, then run this update again; nothing was switched"),
            "{}",
            e.said
        );
    }

    /// The same list, or the same release or a later one: the update goes on.
    #[test]
    fn an_update_its_industry_can_serve_goes_on() {
        for knows in [
            format!("v2.3.0-beta.1 {}", same()),
            format!("v2.3.0 {OTHER}"),
            format!("v2.4.0-alpha.1 {OTHER}"),
        ] {
            let e = update(UPSTREAM, "v2.3.0-beta.1", "v2.3.0", &knows, false);
            went(&e, "v2.3.0");
            assert!(e.said.contains(ASKED), "{knows}: {}", e.said);
        }
    }

    /// An industry that names no release, one that names it in no form that
    /// reads, and none that answers: the update goes on as it did.
    #[test]
    fn an_industry_that_does_not_say_stops_no_update() {
        for knows in [
            "",
            "silent",
            "newest 00",
            &format!("newest {OTHER}"),
            "v2.2.0 00",
        ] {
            let e = update(UPSTREAM, "v2.3.0-beta.1", "v2.3.0", knows, false);
            went(&e, "v2.3.0");
        }
    }

    /// The way back is open whatever the industry knows, and is not asked for;
    /// nor is a factory that has no industry.
    #[test]
    fn the_way_back_and_a_factory_with_no_industry_are_not_asked_about() {
        let old = format!("v2.2.0 {OTHER}");
        for (upstream, from, to) in [
            (UPSTREAM, "v2.4.0", "v2.3.0"),
            ("direct", "v2.3.0-beta.1", "v2.3.0"),
            ("", "v2.3.0-beta.1", "v2.3.0"),
        ] {
            let e = update(upstream, from, to, &old, false);
            went(&e, to);
            assert!(!e.said.contains(ASKED), "{upstream} {from}: {}", e.said);
        }
    }

    /// `--check` says the same and switches nothing. Of a version that is not
    /// on this host it names what it can't tell.
    #[test]
    fn a_look_says_that_industry_goes_first_and_changes_nothing() {
        let old = format!("v2.3.0-beta.1 {OTHER}");
        for (here, tail) in [
            (true, "and not those of v2.3.0: update industry first; until then the update stops before it switches"),
            (false, "and v2.3.0 is newer: update industry first; until then the update stops before it switches, unless v2.3.0 asks the same questions"),
        ] {
            let look = |knows: &str| update_of(UPSTREAM, "v2.3.0-beta.1", "v2.3.0", knows, true, here);
            let e = look(&old);
            assert_eq!(e.rc, Some(0), "{}", e.said);
            assert_eq!(e.current, "v2.3.0-beta.1");
            assert!(e.said.contains("release: would switch to v2.3.0"), "{}", e.said);
            assert!(e.said.contains(tail), "{}", e.said);
            for knows in [&format!("v2.3.0 {OTHER}"), ""] {
                assert!(!look(knows).said.contains(FIRST), "{here} {knows}");
            }
        }
    }
}
