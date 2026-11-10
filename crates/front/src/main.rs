//! `industry-front --repo DIR --env FILE`: run the front proxy.
//!
//! Exit: 64 a bad argument, 78 a missing or malformed setting, 1 the
//! address cannot be listened on.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use front::github::Api;
use front::machine::Incus;
use front::server::{DASHBOARD_PORT, EDGE_PORT, Front, Options};
use settings::LOGIN_NAME;

const USAGE: &str = "usage: industry-front --repo DIR --env FILE

  --repo  the settings directory: industry.toml with its [front], and factories/
  --env   the proxy's secrets, outside the settings directory, mode 600:
          INDUSTRY_OAUTH_CLIENT_SECRET, INDUSTRY_GITHUB_CLIENT_ID, and GH_TOKEN or the GitHub App's
          INDUSTRY_GITHUB_APP_ID, _INSTALLATION and _KEY";

fn args() -> Option<(PathBuf, PathBuf)> {
    let mut repo = None;
    let mut env = None;
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let slot = match flag.as_str() {
            "--repo" => &mut repo,
            "--env" => &mut env,
            _ => return None,
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(PathBuf::from(it.next()?));
    }
    Some((repo?, env?))
}

#[tokio::main]
async fn main() -> ExitCode {
    let Some((repo, env)) = args() else {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    };
    let settings = match settings::front(&repo) {
        Ok(s) => s,
        Err(problems) => {
            eprintln!("{problems}");
            return ExitCode::from(78);
        }
    };
    let secrets = match front::secrets::read(&env, &repo) {
        Ok(s) => s,
        Err(problems) => {
            eprintln!("{}", problems.join("\n"));
            return ExitCode::from(78);
        }
    };
    let client_id = match front::secrets::client_id(&env) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(78);
        }
    };
    let github = Api::new(
        &client_id,
        secrets.client_secret,
        secrets.bot,
        &format!("https://{LOGIN_NAME}.{}/callback", settings.domain),
    );
    let options = Options {
        domain: settings.domain,
        client_id,
        factories: settings.factories,
        dashboard_port: DASHBOARD_PORT,
        edge_port: EDGE_PORT,
        clock: Arc::new(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        }),
    };
    let front = match Front::new(options, github, Incus) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let listener = match tokio::net::TcpListener::bind(settings.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on {}: {e}", settings.listen);
            return ExitCode::from(1);
        }
    };
    front.serve(listener).await;
    ExitCode::SUCCESS
}
