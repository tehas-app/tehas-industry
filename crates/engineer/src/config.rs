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
    /// Where its cycle findings are filed: the millwright's backlog and
    /// components (`MW_BACKLOG`, `MW_COMPONENTS`), read by the filing
    /// route's own rules. An error says why there is nowhere to file, which
    /// holds the findings and nothing else.
    pub filing: Result<millwright::file_issue::Settings, String>,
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
        if let Err(e) = std::fs::read_to_string(f.dir.join("instance.env")) {
            problems.push(format!("factories/{name}/instance.env: {e}"));
            continue;
        }
        // Optional: a factory the millwright does not watch has none.
        let millwright = std::fs::read_to_string(f.dir.join("millwright.env")).unwrap_or_default();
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
        let filing = millwright::file_issue::Settings::read(|k| match k {
            "MW_REPO" => Some(f.repo.clone()),
            "MW_FACTORY" => Some(name.clone()),
            // Only the filed body's footer names it.
            "MW_INDUSTRY" => env_value(&millwright, k).or_else(|| Some("industry".to_owned())),
            _ => env_value(&millwright, k),
        });
        out.push(Setup {
            filing,
            target: Target {
                name: name.clone(),
                repo: f.repo.clone(),
                // The factory's own app's login when it has one, else
                // industry's app's, which GitHub gives the running engineer.
                login: f.app.as_ref().map(settings::FactoryGithub::login),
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
