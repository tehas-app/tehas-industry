//! What the engineer needs of each factory it scores, from the settings:
//! the repository, the account its cycles open pull requests as, where its
//! MCP server is, and its `MW_TRAITS`, which pick its rubrics. Anything missing stops the start (AGENTS.md rule 2).

use settings::{Engineer, Settings, env_value};

use crate::finder::Target;

/// One factory as the engineer reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub target: Target,
    /// Its read-only MCP server: `MW_MCP_URL` of its `millwright.env` when
    /// that sets one, else its dashboard name, where tehas serves `/mcp`, as
    /// the workshop reaches it.
    pub mcp_url: String,
    /// Its `MW_TRAITS` from `millwright.env`; none when unset.
    pub traits: Vec<String>,
}

/// Each factory of `engineer`, or every problem found.
pub fn setups(settings: &Settings, engineer: &Engineer) -> Result<Vec<Setup>, Vec<String>> {
    let mut problems = Vec::new();
    let mut out = Vec::new();
    for name in &engineer.factories {
        let Some(f) = settings.factories.get(name) else {
            problems.push(format!("factories/{name}: missing"));
            continue;
        };
        let instance = match std::fs::read_to_string(f.dir.join("instance.env")) {
            Ok(t) => t,
            Err(e) => {
                problems.push(format!("factories/{name}/instance.env: {e}"));
                continue;
            }
        };
        // Optional: a factory the millwright does not watch has none.
        let millwright = std::fs::read_to_string(f.dir.join("millwright.env")).unwrap_or_default();
        let login = match settings::github_app_in_env(&instance) {
            Ok(app) => app.map(|a| a.login),
            Err(p) => {
                problems.extend(
                    p.into_iter()
                        .map(|p| format!("factories/{name}/instance.env: {p}")),
                );
                continue;
            }
        };
        let mcp_url = match (
            env_value(&millwright, "MW_MCP_URL").filter(|u| !u.is_empty()),
            &f.domain,
        ) {
            (Some(u), _) => u,
            (None, Some(d)) => format!("http://{d}/mcp"),
            (None, None) => {
                problems.push(format!(
                    "factories/{name}: no MCP URL: set MW_MCP_URL in millwright.env or TEHAS_DOMAIN in instance.env"
                ));
                continue;
            }
        };
        let traits =
            match rubrics::parse_traits(&env_value(&millwright, "MW_TRAITS").unwrap_or_default()) {
                Ok(t) => t,
                Err(e) => {
                    problems.push(format!("factories/{name}/millwright.env: MW_TRAITS: {e}"));
                    continue;
                }
            };
        out.push(Setup {
            target: Target {
                name: name.clone(),
                repo: f.repo.clone(),
                login,
            },
            mcp_url,
            traits,
        });
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}
