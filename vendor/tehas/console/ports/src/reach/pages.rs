//! The links and the form of the entry: the sign-in, the new App's
//! form, the installation, the App's own pages and the home page, as
//! [`Pages`] and [`Form`] say them and as the live pages have always
//! been worded (3.13). The plugin makes no page: these are the entry's
//! and core renders them, so a build cannot send a person, with their
//! consent, to another App, or a new App's code to another site.
//!
//! A page's origin is the entry's, its variables are `{owner}`,
//! `{login}`, `{client-id}`, `{back}`, `{state}` alone, and the client
//! secret is in no page and no form (H21). A value put into a page is
//! percent-escaped as it goes, so a name never leaves its string.

use super::{is_client_value, Form, Pages, Reach};

/// The five variables a page may hold (H21).
const OWNER: &str = "{owner}";
const LOGIN: &str = "{login}";
const CLIENT_ID: &str = "{client-id}";
const BACK: &str = "{back}";
const STATE: &str = "{state}";

/// The variables of a page render, each optional: a page that names
/// one the render does not have is refused.
#[derive(Default, Clone, Copy)]
pub struct PageVars<'a> {
    /// The owner, for the organisation's pages.
    pub owner: Option<&'a str>,
    /// A login: the App's slug, or a person's name.
    pub login: Option<&'a str>,
    /// The App's client id, for the sign-in alone.
    pub client_id: Option<&'a str>,
    /// The caller's own callback, for the sign-in alone.
    pub back: Option<&'a str>,
    /// The state core made, for the sign-in and the new App's form.
    pub state: Option<&'a str>,
}

/// The named page of the entry, rendered: `https://{origin}{path}` with
/// each `{word}` of path and query filled from `vars`, each value
/// percent-escaped. A page the entry does not hold is refused.
pub fn page_link(reach: &Reach, name: &str, vars: &PageVars<'_>) -> Result<String, &'static str> {
    let pages = reach
        .exact
        .iter()
        .find_map(|r| r.pages.as_ref())
        .ok_or("the entry holds no pages")?;
    let page = page_of(pages, name).ok_or("the entry holds no such page")?;
    let path = fill(&page.path, vars)?;
    let mut link = format!("https://{}{path}", page.origin);
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (k, value) in &page.query {
        pairs.push((k.clone(), fill(value, vars)?));
    }
    if !pairs.is_empty() {
        link.push('?');
        for (n, (k, value)) in pairs.iter().enumerate() {
            if n > 0 {
                link.push('&');
            }
            link.push_str(k);
            link.push('=');
            link.push_str(value);
        }
    }
    Ok(link)
}

/// The caller's own callback, as the sign-in carries it and the
/// exchange sends it: an http or https address of visible characters,
/// body only, with a host and no credentials and no query or fragment
/// inside the authority. It stands on http where a link does not: it is
/// the caller's own address, checked by the caller before it dials, and
/// the person's browser brings the code back to it.
pub(super) fn is_callback(s: &str) -> bool {
    if s.is_empty() || !s.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return false;
    }
    let rest = match s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
    {
        Some(rest) => rest,
        None => return false,
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    !authority.is_empty() && !authority.contains(['@', '?', '#'])
}

/// The sign-in link, as the live one has always been worded: the
/// authorize page, carrying the App's client id, the caller's own
/// callback and core's state, with sign-up not offered: a person with
/// no account has no standing to sign in for. `back` is the caller's
/// own callback, not a value taken from a request, and it may stand on
/// http as well as https (3.13).
pub fn sign_in(
    reach: &Reach,
    client_id: &str,
    back: &str,
    state: &str,
) -> Result<String, &'static str> {
    if !is_client_value(client_id) {
        return Err("the client id is no client value");
    }
    if !is_callback(back) {
        return Err("the callback is no http or https link of a host");
    }
    if state.is_empty() || !state.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("the state is no word of visible characters");
    }
    page_link(
        reach,
        "sign-in",
        &PageVars {
            owner: None,
            login: None,
            client_id: Some(client_id),
            back: Some(back),
            state: Some(state),
        },
    )
}

/// The page the wizard posts a new App's manifest to: the
/// organisation's or the user's, by `group`. Core renders the form with
/// `grants.full` and writes the page; the link is printed for the
/// person to paste (3.13).
pub fn new_app(reach: &Reach, owner: &str, group: bool) -> Result<String, &'static str> {
    page_link(
        reach,
        if group { "new-app-group" } else { "new-app" },
        &PageVars {
            owner: Some(owner),
            ..Default::default()
        },
    )
}

/// Where the owner installs the App, by its slug.
pub fn install(reach: &Reach, login: &str) -> Result<String, &'static str> {
    page_link(
        reach,
        "install",
        &PageVars {
            login: Some(login),
            ..Default::default()
        },
    )
}

/// The App's own settings page, where a new key is made: the
/// organisation's or the user's, by `group`.
pub fn app_page(
    reach: &Reach,
    owner: &str,
    login: &str,
    group: bool,
) -> Result<String, &'static str> {
    page_link(
        reach,
        if group { "app-group" } else { "app" },
        &PageVars {
            owner: Some(owner),
            login: Some(login),
            ..Default::default()
        },
    )
}

/// The owner's home page.
pub fn home(reach: &Reach, owner: &str) -> Result<String, &'static str> {
    page_link(
        reach,
        "home",
        &PageVars {
            owner: Some(owner),
            ..Default::default()
        },
    )
}

/// The wizard's form of the entry, if it holds one: the field that
/// carries the manifest, the field that carries the state, and the
/// body rendered with `grants.full` (3.13). With no form the wizard
/// takes an existing App only.
pub fn form(reach: &Reach) -> Option<&Form> {
    reach.exact.iter().find_map(|r| r.form.as_ref())
}

fn page_of<'a>(pages: &'a Pages, name: &str) -> Option<&'a super::Page> {
    match name {
        "sign-in" => pages.sign_in.as_ref(),
        "new-app" => pages.new_app.as_ref(),
        "new-app-group" => pages.new_app_group.as_ref(),
        "install" => pages.install.as_ref(),
        "app" => pages.app.as_ref(),
        "app-group" => pages.app_group.as_ref(),
        "home" => pages.home.as_ref(),
        _ => None,
    }
}

/// Fill one page string: every `{word}` whole becomes its value,
/// percent-escaped; a word the render does not have refuses the page.
fn need(held: Option<&str>) -> Result<&str, &'static str> {
    held.ok_or("the page asks a variable the render does not have")
}

fn fill(text: &str, vars: &PageVars<'_>) -> Result<String, &'static str> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let end = rest[a..]
            .find('}')
            .ok_or("the page holds a brace it does not close")?;
        match &rest[a..a + end + 1] {
            OWNER => out.push_str(&escape(need(vars.owner)?)),
            LOGIN => out.push_str(&escape(need(vars.login)?)),
            CLIENT_ID => out.push_str(&escape(need(vars.client_id)?)),
            BACK => out.push_str(&escape(need(vars.back)?)),
            STATE => out.push_str(&escape(need(vars.state)?)),
            other => {
                let _ = other;
                return Err("the page holds no page variable");
            }
        }
        rest = &rest[a + end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Percent-escape all but the unreserved characters, so a name never
/// leaves its string.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
