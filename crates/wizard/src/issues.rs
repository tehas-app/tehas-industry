//! A project's issues, read with GET only.
//!
//! A repository is read with the App installation token the caller hands
//! in, on the same paths, and as a stranger reads it when there is none.
//! Both go through `github_client::anonymous::Anonymous`, which shapes the answers.

use github_client::anonymous::Anonymous;
use serde_json::Value;

use crate::{Secret, valid_repo};

pub struct Issues {
    github: Anonymous,
}

impl Default for Issues {
    fn default() -> Issues {
        Issues {
            github: Anonymous::new(),
        }
    }
}

impl Issues {
    /// Another address: the tests' fake GitHub.
    pub fn at(base: &str) -> Issues {
        Issues {
            github: Anonymous::new_at(base),
        }
    }

    /// At most five issues of `repo` with `words`: number, title, state.
    /// With a token the repository is read as the App, without one as a
    /// stranger.
    pub async fn search(
        &self,
        repo: &str,
        words: &str,
        token: Option<&Secret>,
    ) -> Result<Value, String> {
        check(repo)?;
        self.github
            .search_as(repo, words, token.map(Secret::expose))
            .await
    }

    /// Issue or pull request `number`, with its last comments. One that is
    /// not there is an answer (`exists` false), not a failure.
    pub async fn get(
        &self,
        repo: &str,
        number: u64,
        token: Option<&Secret>,
    ) -> Result<Value, String> {
        check(repo)?;
        self.github
            .issue_as(repo, number, token.map(Secret::expose))
            .await
    }
}

fn check(repo: &str) -> Result<(), String> {
    if valid_repo(repo) {
        Ok(())
    } else {
        Err("the repository name is not allowed".to_owned())
    }
}
