//! `industry-gateway --repo DIR [--secrets DIR] [--records FILE] | --config FILE`:
//! run the model gateway.
//!
//! With `--repo`, the gateway is the one industry's settings describe: the
//! pools' model servers and, as callers, the factories that use industry's
//! models. `--config` reads a gateway file of its own. The secrets it names
//! come from `<secrets>/industry.env` with `--secrets`, which is how a system
//! unit gives them, and from the environment without it. `--records` names
//! the records file in place of `[gateway] records`. What is in flight goes
//! to `live.json` beside the records file.
//!
//! With `--repo`, the adapter listener (issue #1773, building) always
//! runs too, on a socket of its own with mutual TLS, and its records go
//! to `adapter.jsonl` beside the records file. Where the settings name
//! `[gateway] adapter_listen`, `adapter_name` and the certificate files,
//! those are used; where they name none, it stands on the gateway's own
//! listen address at port 8481 under the name `adapter.industry.internal`
//! with the certificate industry makes itself. With no `[gateway]` at
//! all the unit runs the adapter listener alone, on the loopback address,
//! and `--records` must name the records file. It mints as industry's
//! App when `[adapter]` names it and the secrets hold its key under
//! either spelling; a key there that is not an App's stops the gateway
//! with 78, and a key missing under both lets it start, saying the
//! missing key and refusing every token ask with that cause.
//!
//! A start that stops with `--secrets` names each secret the settings ask a
//! person for and it was not given, with the command that sets it.
//!
//! A caller whose key is missing or cannot be one does not stop it: the
//! start says so, and that caller alone is refused.
//!
//! `read-forward` is another program in this one, with a unit and a user of
//! its own: it passes the workshop's connections on to the factories' read
//! interface ([`read_forward`]) and reads no setting and no secret.
//!
//! Exit: 64 a bad argument, 78 a missing or malformed setting, 1 the
//! address cannot be listened on, the serving stopped, or the serving
//! ever returned, without answering, with the step named.

mod adapter;
mod read_forward;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use gateway::config::Config;
use gateway::live::InFlight;
use gateway::proxy::Gateway;

const USAGE: &str = "usage: industry-gateway --repo DIR [--secrets DIR] [--records FILE] | --config FILE | read-forward --listen IP:PORT --workshop IP --factories FILE";

enum Source {
    Repo {
        repo: PathBuf,
        secrets: Option<PathBuf>,
        records: Option<PathBuf>,
    },
    Config(PathBuf),
}

/// What a start is to serve: the pool gateway when the settings have a
/// `[gateway]`, the adapter listener when they are industry's settings at
/// all, and the records file both write beside.
struct Plan {
    config: Option<Config>,
    adapter: Option<adapter::Setup>,
    records: PathBuf,
}

fn args() -> Option<Source> {
    let mut it = std::env::args().skip(1);
    let (mut repo, mut config, mut secrets, mut records) = (None, None, None, None);
    while let Some(a) = it.next() {
        let value = PathBuf::from(it.next()?);
        match a.as_str() {
            "--repo" => repo = Some(value),
            "--config" => config = Some(value),
            "--secrets" => secrets = Some(value),
            "--records" => records = Some(value),
            _ => return None,
        }
    }
    match (repo, config) {
        (Some(repo), None) => Some(Source::Repo {
            repo,
            secrets,
            records,
        }),
        (None, Some(c)) if secrets.is_none() && records.is_none() => Some(Source::Config(c)),
        _ => None,
    }
}

/// The `owner/name` the settings checkout at `repo` was cloned from, read
/// as the workshop reads its own: the repository whose rows may mint the
/// files reads, wherever they are. None, and said, where the checkout names
/// none: its rows are like any other then, a row of the host is held unless the
/// host works on its repository, and every row of the workshop is refused,
/// since its row of that repository cannot be told from the others.
fn settings_repository(repo: &Path) -> Option<String> {
    let dir = repo.to_string_lossy();
    let words = argv_owners::git_argv(&["-C", &dir, "remote", "get-url", "origin"]);
    let asked = Command::new(words[0])
        .args(&words[1..])
        .stdin(Stdio::null())
        .output();
    let name = asked
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| {
            let url = String::from_utf8_lossy(&out.stdout);
            tehas_ports::remote_repo(&url, "github.com", Some("ssh.github.com"))
        });
    if name.is_none() {
        eprintln!(
            "{}: its origin names no settings repository: its row is served no files and is held to /v2/app unless the settings give the host work there, and no row of the workshop is served; set origin to the repository's github.com address, see that git pull works there, and restart the gateway",
            repo.display()
        );
    }
    name.map(|name| name.as_str().to_owned())
}

/// What the gateway says of a secret it does not have: the name and the
/// command that sets it, never a value.
fn wants(name: &str) -> String {
    format!("it wants {name}: printf '%s' \"$VALUE\" | sudo industry secrets set {name}")
}

/// The secrets systemd gave the gateway in `dir`. With no file there it says
/// what it wants, not what is missing: it cannot see what the host holds.
fn given(dir: &Path, s: &settings::Settings) -> Result<BTreeMap<String, String>, String> {
    let found = std::fs::metadata(dir.join("industry.env"));
    if !found.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return gateway::config::secrets_file(dir);
    }
    let mut lines = vec!["systemd gave the gateway no industry.env".to_owned()];
    let asked = settings::secrets::unset(s, |_| false);
    lines.extend(asked.iter().map(|n| wants(n)));
    if asked.is_empty() {
        lines.push("sudo industry init makes the keys it needs".to_owned());
    }
    lines.push("sudo industry secrets list names those already set; when it names them all, look at systemctl cat industry-gateway.service".to_owned());
    Err(lines.join("\n"))
}

#[tokio::main]
async fn main() -> ExitCode {
    let mut words = std::env::args().skip(1);
    if words.next().as_deref() == Some("read-forward") {
        return match read_forward::run(words).await {
            read_forward::Stopped::Words(why) => {
                eprintln!("{why}\n{USAGE}");
                ExitCode::from(64)
            }
            read_forward::Stopped::Listen(why) => {
                eprintln!("{why}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(source) = args() else {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    };
    let env = |var: &str| std::env::var(var).ok();
    // What the settings ask a person for and the secrets file lacks; nothing
    // without `--secrets`, where the command would be the wrong one.
    let mut lacks = Vec::new();
    let (path, plan) = match source {
        Source::Config(path) => {
            let p = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    Config::parse(&text, env).map(|c| Plan {
                        records: c.records.clone(),
                        config: Some(c),
                        adapter: None,
                    })
                });
            (path.display().to_string(), p)
        }
        Source::Repo {
            repo,
            secrets,
            records,
        } => {
            let mut front = repo.display().to_string();
            let p = settings::load(&repo)
                .map_err(|p| p.to_string())
                .and_then(|mut s| {
                    if let (Some(g), Some(r)) = (s.gateway.as_mut(), records.clone()) {
                        g.records = Some(r);
                    }
                    let vars = secrets
                        .map(|dir| given(&dir, &s))
                        .transpose()
                        .inspect_err(|_| front = "the gateway's secrets".to_owned())?;
                    if let Some(vars) = &vars {
                        let held = |n: &str| vars.get(n).is_some_and(|v| !v.trim().is_empty());
                        lacks = settings::secrets::unset(&s, held);
                    }
                    let secret = |v: &str| match &vars {
                        Some(vars) => vars.get(v).cloned(),
                        None => env(v),
                    };
                    // Every industry has the adapter listener.
                    let setup = adapter::Setup::of(&s, secret)?
                        .with_settings(&s, &repo, settings_repository(&repo));
                    match Config::from_settings(&s, secret) {
                        Ok(c) => Ok(Plan {
                            records: c.records.clone(),
                            config: Some(c),
                            adapter: Some(setup),
                        }),
                        // Without a `[gateway]` there is no pool to run: the
                        // adapter listener stands alone on the loopback
                        // address, and the records file must be named.
                        Err(_) if s.gateway.is_none() => match records {
                            Some(records) => Ok(Plan {
                                records,
                                config: None,
                                adapter: Some(setup),
                            }),
                            None => Err(
                                "industry.toml has no [gateway]: name the records file with --records"
                                    .to_owned(),
                            ),
                        },
                        Err(e) => Err(e),
                    }
                });
            (front, p)
        }
    };
    let plan = match plan {
        Ok(p) => p,
        Err(e) => {
            for line in e.lines() {
                eprintln!("{path}: {line}");
            }
            for name in &lacks {
                eprintln!("{path}: {}", wants(name));
            }
            return ExitCode::from(78);
        }
    };
    if let Some(config) = &plan.config {
        for why in &config.left_out {
            eprintln!(
                "{why}: its model calls are refused until the key is right and the gateway starts again"
            );
        }
        if config.serves_nobody() {
            eprintln!("no caller is served: every model call is refused");
        }
    }
    let live_path = match gateway::live::path(&plan.records) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("records: {e}");
            return ExitCode::from(78);
        }
    };
    // Open the records before listening, so a gateway that cannot count
    // never answers.
    if let Err(e) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&plan.records)
    {
        eprintln!("records: cannot open {}: {e}", plan.records.display());
        return ExitCode::from(78);
    }
    // And the gaps file beside them: a gap that could not be kept would be
    // lost.
    if let Err(e) = gateway::records::prepare_gaps(&plan.records) {
        eprintln!("records: {e}");
        return ExitCode::from(78);
    }
    // The adapter listener's certificate, key and records, read before
    // either socket is listened on: a setting that cannot be read stops it.
    let adapter = match plan.adapter.map(|a| a.ready(&plan.records)).transpose() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::from(78);
        }
    };
    let pool = match plan.config {
        Some(config) => {
            let listener = match tokio::net::TcpListener::bind(config.listen).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("cannot listen on {}: {e}", config.listen);
                    return ExitCode::from(1);
                }
            };
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let records = plan.records.clone();
            let live = InFlight::default();
            let watch = live.records.clone();
            tokio::spawn(async move {
                gateway::records::write(
                    &records,
                    gateway::records::ROTATE_BYTES,
                    rx,
                    watch,
                    chrono::Utc::now,
                    |p: &std::path::Path| p.exists(),
                )
                .await
            });
            tokio::spawn(gateway::live::write(
                live_path,
                live.clone(),
                gateway::live::EVERY,
            ));
            Some(Gateway::new(config, tx, live).serve(listener))
        }
        // No `[gateway]`: the adapter listener runs the unit alone.
        None => None,
    };
    let adapter = match adapter {
        Some(a) => match tokio::net::TcpListener::bind(a.listen).await {
            Ok(l) => {
                eprintln!("adapter listener: {} on {}", a.name, a.listen);
                if let Some(missing) = a.key_missing {
                    eprintln!("adapter listener: {}", missing.why);
                    if lacks.iter().any(|n| n == settings::ADAPTER_APP_KEY) {
                        eprintln!("adapter listener: {}", wants(settings::ADAPTER_APP_KEY));
                    }
                }
                Some((a, l))
            }
            Err(e) => {
                eprintln!("cannot listen on {}: {e}", a.listen);
                return ExitCode::from(1);
            }
        },
        None => None,
    };
    match (pool, adapter) {
        (Some(pool), None) => serve_exit(pool.await),
        // Either serving that stops stops the gateway, said the same way.
        (Some(pool), Some((ready, l))) => tokio::select! {
            answer = pool => serve_exit(answer),
            answer = adapter::serve(ready, l) => serve_exit(answer),
        },
        (None, Some((ready, l))) => serve_exit(adapter::serve(ready, l).await),
        // Never reached: `--config` always has a pool and `--repo` always
        // has the adapter listener.
        (None, None) => serve_stopped("nothing to serve"),
    }
}

/// The exit a finished serving maps to: a serving that could not start,
/// stopped, or ever returned names its step and exits failed.
fn serve_exit(answer: Result<(), String>) -> ExitCode {
    match answer {
        // The never-happens guard (#2191): the accept loop has no end, so
        // a serving that ever returns has stopped answering without an
        // error to name. It is said like a stopped one and fails closed.
        Ok(()) => serve_stopped("serving returned"),
        Err(why) => serve_stopped(&why),
    }
}

/// The one line a serving that never answers says: the gateway's word and
/// the step that failed, which `serve` names.
fn stop_line(why: &str) -> String {
    format!("gateway: {why}")
}

/// A serving that could not start, stopped, or ever returned exits
/// failed: it answered nothing, so a success would say otherwise, and
/// the unit's `Restart=on-failure` takes the restart from there (#2182,
/// the returned case #2191).
fn serve_stopped(why: &str) -> ExitCode {
    eprintln!("{}", stop_line(why));
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::{Command, ExitCode, serve_exit, serve_stopped, settings_repository, stop_line};

    /// The settings repository is the one the checkout was cloned from,
    /// asked from the folder of the settings inside it too, and none where
    /// the checkout says none or is no checkout.
    #[test]
    fn the_settings_repository_is_the_checkouts_own_origin() {
        let dir = testing::TestDir::new("gateway-settings-repo");
        let settings = dir.path().join("settings");
        std::fs::create_dir(&settings).unwrap();
        let root = dir.path().to_string_lossy();
        let git = |args: &[&str]| {
            let words = argv_owners::git_argv(&[&["-C", root.as_ref()], args].concat());
            let out = Command::new(words[0]).args(&words[1..]).output().unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
        };
        git(&["init", "--quiet"]);
        assert_eq!(settings_repository(&settings), None, "no origin yet");
        git(&[
            "remote",
            "add",
            "origin",
            "git@github.com:acme/settings.git",
        ]);
        assert_eq!(
            settings_repository(&settings).as_deref(),
            Some("acme/settings")
        );
        git(&["remote", "set-url", "origin", "/srv/settings"]);
        assert_eq!(settings_repository(&settings), None, "no site's address");
    }

    /// A gateway whose serving stopped without answering says the failed
    /// step and exits failed (#2182). The dead socket behind the failed
    /// hand-offs cannot be made in a test without racing a closed fd
    /// against the reactor's fd use, so the step-to-exit mapping stands
    /// pinned here instead.
    #[test]
    fn a_stopped_serve_names_its_step_and_exits_failed() {
        assert_eq!(
            stop_line("socket hand-off: bad fd"),
            "gateway: socket hand-off: bad fd"
        );
        assert_eq!(serve_stopped("socket hand-off: bad fd"), ExitCode::FAILURE);
    }

    /// A serving that ever returns has stopped answering without an
    /// error to name: the accept loop has no end, so a return is never a
    /// success story (#2191).
    #[test]
    fn a_serving_that_returns_exits_failed() {
        assert_eq!(serve_exit(Ok(())), ExitCode::FAILURE);
    }
}
