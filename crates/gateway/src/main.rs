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
//! With `--repo`, `[gateway] adapter_listen` also runs the adapter
//! listener (issue #1773, building), on a socket of its own with mutual
//! TLS, and its records go to `adapter.jsonl` beside the records file. It
//! mints as industry's App when `[adapter]` names it and the secrets hold
//! its key; a key there that is not an App's stops the gateway with 78.
//!
//! Exit: 64 a bad argument, 78 a missing or malformed setting, 1 the
//! address cannot be listened on, the serving stopped, or the serving
//! ever returned, without answering, with the step named.

mod adapter;

use std::path::PathBuf;
use std::process::ExitCode;

use gateway::config::Config;
use gateway::live::InFlight;
use gateway::proxy::Gateway;

const USAGE: &str =
    "usage: industry-gateway --repo DIR [--secrets DIR] [--records FILE] | --config FILE";

enum Source {
    Repo {
        repo: PathBuf,
        secrets: Option<PathBuf>,
        records: Option<PathBuf>,
    },
    Config(PathBuf),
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

#[tokio::main]
async fn main() -> ExitCode {
    let Some(source) = args() else {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    };
    let env = |var: &str| std::env::var(var).ok();
    let mut adapter_setup = None;
    let (path, config) = match source {
        Source::Config(path) => {
            let c = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| Config::parse(&text, env));
            (path, c)
        }
        Source::Repo {
            repo,
            secrets,
            records,
        } => {
            let c = settings::load(&repo)
                .map_err(|p| p.to_string())
                .and_then(|mut s| {
                    if let (Some(g), Some(r)) = (s.gateway.as_mut(), records) {
                        g.records = Some(r);
                    }
                    let vars = secrets
                        .map(|dir| gateway::config::secrets_file(&dir))
                        .transpose()?;
                    let secret = |v: &str| match &vars {
                        Some(vars) => vars.get(v).cloned(),
                        None => env(v),
                    };
                    adapter_setup = adapter::Setup::of(&s, secret).transpose()?;
                    Config::from_settings(&s, secret)
                });
            (repo, c)
        }
    };
    let path = path.display();
    let config = match config {
        Ok(c) => c,
        Err(e) => {
            for line in e.lines() {
                eprintln!("{path}: {line}");
            }
            return ExitCode::from(78);
        }
    };
    for why in &config.left_out {
        eprintln!("{why}: its model calls are refused until industry init makes the key");
    }
    let live_path = match gateway::live::path(&config.records) {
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
        .open(&config.records)
    {
        eprintln!("records: cannot open {}: {e}", config.records.display());
        return ExitCode::from(78);
    }
    // And the gaps file beside them: a gap that could not be kept would be
    // lost.
    if let Err(e) = gateway::records::prepare_gaps(&config.records) {
        eprintln!("records: {e}");
        return ExitCode::from(78);
    }
    // The adapter listener's certificate, key and records, read before
    // either socket is listened on: a setting that cannot be read stops it.
    let adapter = match adapter_setup.map(|a| a.ready(&config.records)).transpose() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::from(78);
        }
    };
    let listener = match tokio::net::TcpListener::bind(config.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on {}: {e}", config.listen);
            return ExitCode::from(1);
        }
    };
    let adapter = match adapter {
        Some(a) => match tokio::net::TcpListener::bind(a.listen).await {
            Ok(l) => Some((a, l)),
            Err(e) => {
                eprintln!("cannot listen on {}: {e}", a.listen);
                return ExitCode::from(1);
            }
        },
        None => None,
    };
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let records = config.records.clone();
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
    let pool = Gateway::new(config, tx, live).serve(listener);
    match adapter {
        None => serve_exit(pool.await),
        // Either serving that stops stops the gateway, said the same way.
        Some((ready, l)) => tokio::select! {
            answer = pool => serve_exit(answer),
            answer = adapter::serve(ready, l) => serve_exit(answer),
        },
    }
}

/// The exit a finished serving maps to: a serving that could not start,
/// stopped, or ever returned names its step and exits failed.
fn serve_exit(answer: Result<(), String>) -> ExitCode {
    match answer {
        // The never-happens guard (#2191): `axum::serve` is handed no
        // shutdown and its run answers never, so a serving that ever
        // returns has stopped answering without an error to name. It is
        // said like a stopped one and fails closed.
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
    use super::{ExitCode, serve_exit, serve_stopped, stop_line};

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
    /// error to name: `axum::serve` is handed no shutdown and its run
    /// answers never, so a return is never a success story (#2191).
    #[test]
    fn a_serving_that_returns_exits_failed() {
        assert_eq!(serve_exit(Ok(())), ExitCode::FAILURE);
    }
}
