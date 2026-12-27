//! What the target's own store says of the host's store, asked before current
//! moves with the dry run install.sh asks before its first copy: a version that
//! cannot read the store is not switched to, and one that brings it to a newer
//! schema says first that there is no way back on the same data.

use super::{root, timed, Host};
use crate::setup::manifest;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use tehas_core::home::{Home, State};

/// The target's own store, in its tree.
const STORE: &str = "libexec/store";
const STORE_LIMIT: u32 = 120;
const STORE_SAID: usize = 64 * 1024;
/// Every setting an `init` asks for, for a store nobody keeps.
const INIT: [&str; 9] = [
    "init",
    "--version",
    "v0.0.0",
    "--commit",
    "0000000",
    "--instance",
    "judge",
    "--repo",
    "judge/judge",
];

/// What a person reads before the switch, nothing when the store stays as it
/// is. The refusal is the status of the update and its words.
pub(crate) fn judge(
    host: &Host,
    tree: &Path,
    target: &str,
) -> Result<Option<String>, (u8, String)> {
    let home = Home::new(&host.home);
    let (db, copies) = (home.state(State::StoreDb), home.state(State::Backups));
    // Anything in its place is the store's to judge, as install.sh has it.
    if fs::symlink_metadata(&db).is_err() {
        return Ok(None);
    }
    let mut ask = timed(STORE_LIMIT, tree.join(STORE));
    ask.args(["migrate", "--dry-run"])
        .env("TEHAS_HOME", &host.home);
    let (rc, said, _) = crate::store::merged_up_to(&mut ask, STORE_SAID);
    let answer = said
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|a| a["verb"] == "migrate" && a["dry_run"] == true);
    match answer.map(|a| (a["from"].as_i64(), a["to"].as_i64())) {
        Some((Some(from), Some(to))) if rc == 0 && from == to => Ok(None),
        Some((Some(from), Some(to))) if rc == 0 => Ok(Some(format!(
            "store: {target} brings the store from schema {from} to {to}, and there is no way back on the same data: keep the copy tehas-{from}-<time>.db that the update writes in {} before it changes the store",
            copies.display()
        ))),
        _ if rc == 78 => Err((
            78,
            refusal(
                &said,
                &db,
                &copies,
                target,
                &|| schema_of(tree),
                root::way_back(tree, target),
            ),
        )),
        _ => Err((1, format!(
            "{said}store: {target} did not say whether it can read this host's store; nothing was switched"
        ))),
    }
}

/// The schema the target's own store writes, as it answers to an `init` in a
/// folder of this run that is gone after it. None when it does not say.
fn schema_of(tree: &Path) -> Option<i64> {
    let home = std::env::temp_dir().join(format!("tehas-judge.{}", manifest::new_state().ok()?));
    fs::DirBuilder::new().mode(0o700).create(&home).ok()?;
    let mut ask = timed(STORE_LIMIT, tree.join(STORE));
    ask.args(INIT).env("TEHAS_HOME", &home);
    let (rc, said, _) = crate::store::merged_up_to(&mut ask, STORE_SAID);
    let _ = fs::remove_dir_all(&home);
    said.lines()
        .filter(|_| rc == 0)
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|a| a["verb"] == "init")?["schema"]
        .as_i64()
}

/// The refused way down, with the copy it goes back on and root's step of it;
/// or, for another refusal, the store's own line.
fn refusal(
    said: &str,
    db: &Path,
    copies: &Path,
    target: &str,
    reads: &dyn Fn() -> Option<i64>,
    step: Option<String>,
) -> String {
    let newer = said.lines().find(|l| l.starts_with("store: future "));
    let Some(schema) = newer.and_then(|l| l.rsplit(' ').next()?.parse::<i64>().ok()) else {
        return format!(
            "{said}store: {target} cannot take this host's store; nothing was switched"
        );
    };
    let no = format!("store: {target} cannot read this host's store, which a newer version brought to schema {schema}; nothing was switched");
    let Some(reads) = reads() else {
        return format!(
            "{no}\nstore: {target} did not say which schema it reads, so no copy in {} is named as the way back",
            copies.display()
        );
    };
    match copy_up_to(copies, reads) {
        Some(copy) => format!(
            "{no}\nstore: the way back is the copy from before that, {}; what was recorded after it was made is not in it\nstore: to go back, stop the units and put the copy in the place of {}, as \"Backups and restore\" in the manual says, then run tehas update --to {target} before the units start again{}",
            copy.display(),
            db.display(),
            step.map(|step| format!("\n{step}")).unwrap_or_default()
        ),
        None => format!(
            "{no}\nstore: {} holds no copy that {target} reads, of schema {reads} or older, so there is no way back to {target} on this host",
            copies.display()
        ),
    }
}

/// The newest of the copies migrations made, `tehas-<schema>-<time>.db`, of a
/// schema up to this one: a copy of a newer one is refused as the store is.
fn copy_up_to(copies: &Path, schema: i64) -> Option<PathBuf> {
    let made = |path: &PathBuf| {
        let name = path.file_name()?.to_str()?;
        let mut words = name.strip_prefix("tehas-")?.strip_suffix(".db")?.split('-');
        let of: i64 = words.next()?.parse().ok()?;
        let time: i64 = words.next()?.parse().ok()?;
        let again: u32 = words.next().map_or(Some(0), |n| n.parse().ok())?;
        (of <= schema).then_some((time, of, again))
    };
    let all = fs::read_dir(copies).ok()?.flatten().map(|e| e.path());
    all.filter(|p| made(p).is_some()).max_by_key(made)
}

#[cfg(test)]
mod tests {
    use super::super::testing::{dir, Dir};
    use super::super::{release, Plan};
    use super::*;
    use std::process::Command;
    use tehas_ports::{fake, Actor, Caller, Site};

    /// The move of the child's host to the version named, ended with its status.
    #[test]
    fn the_move_child() {
        let Ok(home) = std::env::var("TEHAS_MOVE_LAW") else {
            return;
        };
        let (home, to) = (PathBuf::from(home), std::env::var("TEHAS_MOVE_TO").unwrap());
        let (image, from) = ("tehas/pi-rukas:uid1000".to_string(), String::new());
        let world = fake::World::new().release(&to, &[]).release("v3.0.0", &[]);
        let site = |by: &Actor, _: &str, _| {
            fake::FakeSite::new(&world).code_host(by, Caller::new("update"))
        };
        let host = Host { home, image, from };
        let rc = release::go(&site, &host, Some(&to), &mut Plan::default());
        std::process::exit(rc.into());
    }

    /// [`moved_to`] v2.0.0.
    fn moved(body: &str) -> (Option<i32>, String, String, Dir) {
        moved_to("v2.0.0", body)
    }

    /// A host on v3.0.0 told to go to `to`, whose store answers the dry run
    /// with `body`: the status, the whole output, and the version it runs.
    fn moved_to(to: &str, body: &str) -> (Option<i32>, String, String, Dir) {
        let d = dir("judge");
        let home = Home::new(d.0.path());
        d.file(home.state(State::StoreDb), "");
        for copy in [
            "35-100", "35-900", "35-900-1", "36-950", "400-950", "401-990", "20261220",
        ] {
            d.file(
                home.state(State::Backups).join(format!("tehas-{copy}.db")),
                "",
            );
        }
        std::os::unix::fs::symlink("versions/v3.0.0", d.0.join("current")).unwrap();
        for tag in [to, "v3.0.0"] {
            d.file(format!("versions/{tag}/VERSION"), &format!("{tag}\n"));
        }
        d.file(
            format!("versions/{to}/lib/config.sh"),
            "tehas_load() { :; }\ntehas_require_instance_settings() { :; }\n",
        );
        let store = d.file(Path::new("versions").join(to).join(STORE), "");
        let init = format!(
            "[ \"$*\" != \"{}\" ] || {{ echo '{{\"verb\":\"init\",\"schema\":35}}'; exit 0; }}",
            INIT.join(" ")
        );
        let asked = "[ \"$*:$TEHAS_HOME\" = \"migrate --dry-run:${0%/versions/*}\" ] || exit 64";
        tehas_core::testing::write_exe(store, format!("#!/bin/sh\n{init}\n{asked}\n{body}\n"))
            .unwrap();
        let said = d.file("said", "");
        let out = fs::File::create(&said).unwrap();
        let ended = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "update::judge::tests::the_move_child",
                "--nocapture",
            ])
            .env("TEHAS_MOVE_LAW", d.0.path())
            .env("TEHAS_MOVE_TO", to)
            .env("TEHAS_RELEASE_REPO", "")
            .env("TEHAS_REPO", "acme/widget")
            .stderr(out.try_clone().unwrap())
            .stdout(out)
            .status()
            .unwrap();
        let current = fs::read_link(d.0.join("current")).unwrap();
        let current = current.file_name().unwrap().to_str().unwrap().to_string();
        (ended.code(), fs::read_to_string(said).unwrap(), current, d)
    }

    fn dry(from: i64, to: i64) -> String {
        format!("echo '{{\"api\":1,\"verb\":\"migrate\",\"ok\":true,\"dry_run\":true,\"from\":{from},\"to\":{to}}}'")
    }

    /// What the real store answers the dry run of a store at this schema, the
    /// version SQLite keeps at byte 60 of the file.
    fn refused(schema: i32) -> (u8, String) {
        refused_with(|bytes| bytes[60..64].copy_from_slice(&schema.to_be_bytes()))
    }

    /// What the real store answers the dry run of a store it made and `change`
    /// then wrote in.
    fn refused_with(change: impl Fn(&mut Vec<u8>)) -> (u8, String) {
        let d = dir("newer");
        let call = |words: &str| {
            let words: Vec<&str> = words.split(' ').collect();
            store::call(&d.0, &words, &mut std::io::empty())
        };
        call("init --version v2.0.0 --commit aaaaaaa --instance widget --repo acme/widget")
            .unwrap();
        let file = Home::new(d.0.path()).state(State::StoreDb);
        let mut bytes = fs::read(&file).unwrap();
        change(&mut bytes);
        fs::write(&file, bytes).unwrap();
        call("migrate --dry-run").unwrap_err()
    }

    /// The store of 2.3.0-alpha.2 has no `poll_cost.adapter`: the column under
    /// another name of the same length makes one, at the 37 that a 2.2 release
    /// brought it to.
    #[test]
    fn the_store_of_2_3_0_alpha_2_stops_the_update_before_current_moves() {
        let (status, line) = refused_with(|bytes| {
            let column = b"adapter INTEGER NOT NULL DEFAULT 0";
            let at: Vec<usize> = (0..bytes.len() - column.len())
                .filter(|&i| bytes[i..].starts_with(column))
                .collect();
            assert_eq!(at.len(), 1);
            bytes[at[0]..at[0] + 7].copy_from_slice(b"adaptor");
            bytes[60..64].copy_from_slice(&37i32.to_be_bytes());
        });
        assert_eq!(status, 78, "{line}");
        let quoted = line.replace('\'', "'\\''");
        let (rc, said, current, _d) = moved(&format!("echo '{quoted}' >&2; exit {status}"));
        assert_eq!((rc, current.as_str()), (Some(78), "v3.0.0"), "{said}");
        assert!(
            said.ends_with(&format!(
                "{line}\nstore: v2.0.0 cannot take this host's store; nothing was switched\n"
            )),
            "{said}"
        );
        assert!(line.contains("tehas-35-<time>.db"), "{line}");
    }

    #[test]
    fn a_version_that_cannot_read_the_store_is_refused_with_the_way_back() {
        let (status, line) = refused(400);
        let (rc, said, current, d) = moved(&format!("echo '{line}' >&2; exit {status}"));
        assert_eq!((rc, current.as_str()), (Some(78), "v3.0.0"), "{said}");
        let copies = Home::new(d.0.path()).state(State::Backups);
        assert!(said.ends_with(&format!(
            "store: v2.0.0 cannot read this host's store, which a newer version brought to schema 400; nothing was switched\nstore: the way back is the copy from before that, {}/tehas-35-900-1.db; what was recorded after it was made is not in it\nstore: to go back, stop the units and put the copy in the place of {}, as \"Backups and restore\" in the manual says, then run tehas update --to v2.0.0 before the units start again\n",
            copies.display(),
            Home::new(d.0.path()).state(State::StoreDb).display()
        )), "{said}");
        for (reads, word) in [
            (
                Some(34),
                "holds no copy that v2.0.0 reads, of schema 34 or older, so there is no way back to v2.0.0 on this host",
            ),
            (None, "is named as the way back"),
        ] {
            let none = refusal("store: future 37", &d.0, &copies, "v2.0.0", &|| reads, None);
            assert!(none.ends_with(word), "{none}");
        }
    }

    /// The way back to a 2.1 names root's step after the update; that to any
    /// other version says nothing of it.
    #[test]
    fn the_refused_way_back_to_a_2_1_names_roots_step_after_the_update() {
        let (status, line) = refused(400);
        let body = format!("echo '{line}' >&2; exit {status}");
        for (to, owed) in [("v2.1.3", true), ("v2.0.0", false), ("v2.2.1", false)] {
            let (rc, said, current, _d) = moved_to(to, &body);
            assert_eq!((rc, current.as_str()), (Some(78), "v3.0.0"), "{said}");
            let order = format!("then run tehas update --to {to} before the units start again\n");
            let (_, after) = said.split_once(&order).expect(&said);
            assert_eq!(!after.is_empty(), owed, "{said}");
            if owed {
                assert!(
                    after.starts_with("release: v2.1.3 cannot use what"),
                    "{said}"
                );
                assert!(
                    after.contains("Root's step, once v2.1.3 is installed"),
                    "{said}"
                );
                let user = crate::account::name();
                assert!(after.contains(&format!(
                    " /opt/tehas checkout --detach v2.1.3 && sudo /opt/tehas/bootstrap.sh plugins {user} --repo acme/widget\n  then reboot, or run sudo loginctl terminate-user {user} and log in again"
                )), "{said}");
            }
        }
    }

    /// A host that went from schema 35 to 36 and then to 37 holds a copy of
    /// each, and a target that reads 35 is refused the newer of them too.
    #[test]
    fn the_copy_named_is_the_newest_the_target_reads_and_not_the_newest_there_is() {
        let d = dir("copies");
        for copy in ["35-100", "36-200"] {
            d.file(format!("tehas-{copy}.db"), "");
        }
        for (reads, copy) in [(35, "35-100"), (36, "36-200")] {
            let said = refusal(
                "store: future 37",
                &d.0,
                &d.0,
                "v2.0.0",
                &|| Some(reads),
                None,
            );
            assert!(said.contains(&format!("/tehas-{copy}.db;")), "{said}");
        }
    }

    /// The words of [`INIT`] and the answer read here are the real store's.
    #[test]
    fn the_real_store_answers_the_init_with_its_schema() {
        let d = dir("init");
        let said = store::call(&d.0, &INIT, &mut std::io::empty()).unwrap();
        let script = format!("#!/bin/sh\necho '{}'\n", said.trim());
        tehas_core::testing::write_exe(d.file(STORE, ""), script).unwrap();
        let file = fs::read(Home::new(d.0.path()).state(State::StoreDb)).unwrap();
        let schema = i32::from_be_bytes(file[60..64].try_into().unwrap());
        assert_eq!(schema_of(d.0.path()), Some(schema.into()), "{said}");
    }

    #[test]
    fn an_update_that_moves_the_store_says_first_that_there_is_no_way_back() {
        let (rc, said, current, d) = moved(&dry(35, 40));
        assert_eq!((rc, current.as_str()), (Some(0), "v2.0.0"), "{said}");
        assert!(said.contains(&format!(
            "\nstore: v2.0.0 brings the store from schema 35 to 40, and there is no way back on the same data: keep the copy tehas-35-<time>.db that the update writes in {} before it changes the store\nrelease: current is v2.0.0, was v3.0.0\n",
            Home::new(d.0.path()).state(State::Backups).display()
        )), "{said}");
    }

    #[test]
    fn a_store_that_stays_as_it_is_adds_nothing() {
        let (rc, said, current, _d) = moved(&dry(35, 35));
        assert_eq!((rc, current.as_str()), (Some(0), "v2.0.0"), "{said}");
        assert!(!said.contains("store:"), "{said}");
    }

    #[test]
    fn a_store_that_gives_no_answer_or_another_refusal_switches_nothing() {
        for (body, status, word) in [
            ("exit 0", 1, "did not say"),
            (
                "echo 'store: corrupt the database: torn' >&2; exit 78",
                78,
                "store: corrupt the database: torn\nstore: v2.0.0 cannot take",
            ),
        ] {
            let (rc, said, current, _d) = moved(body);
            assert_eq!((rc, current.as_str()), (Some(status), "v3.0.0"), "{said}");
            assert!(
                said.contains(word) && said.ends_with("; nothing was switched\n"),
                "{said}"
            );
        }
    }
}
