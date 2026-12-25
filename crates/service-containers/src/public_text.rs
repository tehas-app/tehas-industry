//! What a person is told of a workshop that holds a public repository and a
//! private one, by `workshop create` and `doctor`: the gateway lets no text
//! of the chat out to the public one.

use provision::create::Runner;
use settings::Settings;

/// The lines about it, none where there is nothing to say. Each repository is
/// asked for as a stranger asks, and one that cannot be asked is said.
pub fn notes<R: Runner>(r: &R, s: &Settings) -> Vec<String> {
    let Some(w) = &s.workshop else {
        return Vec::new();
    };
    let all = match settings::view::workshop_repos(s) {
        Ok((repos, _)) => repos,
        Err(e) => return vec![format!("the workshop's repositories do not read: {e}")],
    };
    let (mut public, mut private, mut lines) = (Vec::new(), Vec::new(), Vec::new());
    if all.len() > 1 {
        let shown = r.public(&all);
        for (repo, shown) in all.into_iter().zip(shown) {
            match shown {
                Ok(true) => public.push(repo),
                Ok(false) => private.push(repo),
                Err(e) if w.public_text => {
                    lines.push(format!("whether {repo} is public is not known: {e}"));
                }
                Err(e) => lines.push(format!(
                    "whether {repo} is public is not known: {e}. Where the gateway cannot read it either, it holds the chat's text back"
                )),
            }
        }
    }
    let mixed = !public.is_empty() && !private.is_empty();
    if w.public_text {
        let though = if mixed {
            " though the workshop also holds a private one"
        } else {
            ""
        };
        lines.push(format!(
            "industry.toml: [workshop] public_text is true: the chat may write text on a public repository{though}"
        ));
    } else if mixed {
        lines.push(format!(
            "public and private repositories share the workshop: {} public, {} private. On a public one the chat opens, edits, comments on and closes nothing: it gives you the text to post yourself. It reads there and sets labels as before. `public_text = true` under [workshop] in industry.toml lifts this",
            public.join(", "),
            private.join(", ")
        ));
    }
    lines
}
