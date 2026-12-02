//! `industry-wizard`: the ticket wizard's service.
//!
//! `serve` reads its config and its secrets, refuses to start with any
//! missing or malformed (78), then keeps each factory's checkout fresh in the
//! background and serves the pages and the API.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use model_client::Gateway;
use wizard::Store;
use wizard::Workshop;
use wizard::config::{self, Config};
use wizard::tools::Checkout;
use wizard::tools::Issues;
use wizard::tools::Tools;
use wizard::web::App;
use wizard::{Secret, Token};

const USAGE: &str = "usage: industry-wizard serve --config FILE --state DIR --secrets DIR
  serve   the ticket wizard's pages and API
          --config   its config.json
          --state    where it keeps its drafts and each factory's checkout
          --secrets  the secrets as files of mode 600, each named by its
                     variable: millwright's gateway key
  The key the workshop takes from the wizard is INDUSTRY_WIZARD_KEY in the
  environment. The wizard holds no App key: the workshop mints its read
  tokens.
exit: 0 done, 1 failed, 64 bad argument, 78 a setting or secret missing or wrong";

/// How often each checkout is refreshed and old drafts are swept.
const KEEP_UP: Duration = Duration::from_secs(600);

struct Serve {
    config: PathBuf,
    state: PathBuf,
    secrets: PathBuf,
}

fn parse(args: &[String]) -> Result<Serve, String> {
    let [verb, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    if verb != "serve" {
        return Err(USAGE.into());
    }
    let mut flags: BTreeMap<&str, &str> = BTreeMap::new();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let name = match flag.as_str() {
            f @ ("--config" | "--state" | "--secrets") => f,
            _ => return Err(USAGE.into()),
        };
        let value = it
            .next()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("{name} needs a value"))?;
        if flags.insert(name, value).is_some() {
            return Err(format!("{name} is given twice"));
        }
    }
    let need = |n: &str| {
        flags
            .get(n)
            .map(PathBuf::from)
            .ok_or_else(|| format!("serve needs {n}"))
    };
    Ok(Serve {
        config: need("--config")?,
        state: need("--state")?,
        secrets: need("--secrets")?,
    })
}

struct Ready {
    config: Config,
    gateway_key: Secret,
    workshop_key: Secret,
}

fn ready(s: &Serve) -> Result<Ready, Vec<String>> {
    let config = config::load(&s.config).map_err(|e| vec![e])?;
    let mut problems = Vec::new();
    let gateway_key = config::secret(&s.secrets.join(settings::gateway_key_env(config::CALLER)))
        .map_err(|e| problems.push(e))
        .unwrap_or_default();
    // In the environment, as the workshop reads its own: never on a command line.
    let workshop_key = std::env::var(settings::WIZARD_KEY)
        .ok()
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| {
            problems.push(format!("{} is not set", settings::WIZARD_KEY));
            String::new()
        });
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Ready {
        config,
        gateway_key: Secret::new(gateway_key),
        workshop_key: Secret::new(workshop_key),
    })
}

/// Each checkout refreshed and old drafts swept, every ten minutes, off any
/// turn's path: a refresh holds the checkout's write lock while `git` runs.
/// Each refresh uses its factory's read token, asked of the workshop when the one
/// held is near its end.
async fn keep_up(app: Arc<App<Gateway>>) {
    loop {
        for (name, site) in app.sites() {
            let t = site.tools.token().await;
            let empty = Secret::new("");
            let with = t.as_deref().unwrap_or(&empty);
            if let Err(e) = site.tools.checkout.refresh(with).await {
                eprintln!("industry-wizard: {name}: {e}");
            }
        }
        let now = net::now();
        match app.store().sweep(now) {
            Ok(0) => {}
            Ok(n) => eprintln!("industry-wizard: {n} drafts untouched for 30 days were discarded"),
            Err(e) => eprintln!("industry-wizard: {e}"),
        }
        tokio::time::sleep(KEEP_UP).await;
    }
}

async fn serve(s: Serve) -> ExitCode {
    let r = match ready(&s) {
        Ok(r) => r,
        Err(problems) => {
            for p in problems {
                eprintln!("industry-wizard: {p}");
            }
            return ExitCode::from(78);
        }
    };
    let w = &r.config.wizard;
    let checkouts = s.state.join("checkouts");
    if let Err(e) = std::fs::create_dir_all(&checkouts) {
        eprintln!("industry-wizard: {}: {e}", checkouts.display());
        return ExitCode::from(1);
    }
    let store = match Store::open(&s.state.join("wizard.db")) {
        Ok(st) => st,
        Err(e) => {
            eprintln!("industry-wizard: {e}");
            return ExitCode::from(1);
        }
    };
    let reach = |key: &Secret| {
        Workshop::new(
            &r.config.workshop.url,
            &r.config.workshop.landing,
            key.clone(),
        )
    };
    // One client for the people's calls, one for the read tokens.
    let (workshop, tokens) = match (reach(&r.workshop_key), reach(&r.workshop_key)) {
        (Ok(f), Ok(t)) => (f, Arc::new(t)),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("industry-wizard: {e}");
            return ExitCode::from(78);
        }
    };
    let model = Gateway::new(
        &r.config.gateway_url,
        &w.pool,
        r.gateway_key.expose().to_owned(),
        &w.model,
    );
    let mut app = App::new(model, store, workshop, w.limits);
    for (name, f) in &r.config.factories {
        let checkout = Checkout::at(&checkouts.join(name), &f.repo);
        let tools = Tools::new(
            name,
            &f.project,
            &f.repo,
            Arc::new(checkout),
            Issues::default(),
            Arc::new(Token::from_workshop(Arc::clone(&tokens), name)),
        )
        .with_limits(w.limits);
        app.add(name, tools, f.dashboard.clone());
    }
    let app = Arc::new(app);
    let listener = match tokio::net::TcpListener::bind(w.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("industry-wizard: {}: {e}", w.listen);
            return ExitCode::from(1);
        }
    };
    tokio::spawn(keep_up(Arc::clone(&app)));
    // axum's serve does not return: its loop answers accept errors
    // inside itself, and `LoudListener` says them (#2185). A serving
    // that ever does return is named and exits failed, so the unit
    // restarts.
    if let Err(e) = app.serve(listener).await {
        eprintln!("industry-wizard: serving: {e}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args) {
        Ok(s) => serve(s).await,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(64)
        }
    }
}
