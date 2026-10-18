//! `industry-gateway --repo DIR | --config FILE`: run the model gateway.
//!
//! With `--repo`, the gateway is the one industry's settings describe: the
//! pools' model servers and, as callers, the factories that use industry's
//! models. `--config` reads a gateway file of its own. Either way the
//! secrets it names come from the environment.
//!
//! Exit: 64 a bad argument, 78 a missing or malformed setting, 1 the
//! address cannot be listened on.

use std::path::Path;
use std::process::ExitCode;

use gateway::config::Config;
use gateway::proxy::Gateway;

const USAGE: &str = "usage: industry-gateway --repo DIR | --config FILE";

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [flag, path] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    };
    let env = |var: &str| std::env::var(var).ok();
    let config = match flag.as_str() {
        "--config" => std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|text| Config::parse(&text, env)),
        "--repo" => settings::load(Path::new(path))
            .map_err(|p| p.to_string())
            .and_then(|s| Config::from_settings(&s, env)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(64);
        }
    };
    let config = match config {
        Ok(c) => c,
        Err(e) => {
            for line in e.lines() {
                eprintln!("{path}: {line}");
            }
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
    let listener = match tokio::net::TcpListener::bind(config.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on {}: {e}", config.listen);
            return ExitCode::from(1);
        }
    };
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let records = config.records.clone();
    tokio::spawn(async move { gateway::records::write(&records, rx).await });
    Gateway::new(config, tx).serve(listener).await;
    ExitCode::SUCCESS
}
