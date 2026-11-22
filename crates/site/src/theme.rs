//! The factory's look, as the pinned tehas release ships it: the theme, its
//! fonts and their licence, the favicon and the wordmark, read from `vendor/tehas/host/fun`,
//! which only `cargo xtask tehas pull` writes. Every page of industry wears
//! them and no crate keeps a copy. What industry adds to the theme is its own
//! file, `crates/workshop/assets/theme-industry.css`.
//!
//! The workshop's pages also wear the base, the top bar, the panels and the
//! foot of the factory's dashboard, [`business`]: the rules of the release's
//! `business.css` they share, picked by selector, so the rest of the
//! dashboard's stylesheet never reaches them.

/// The theme's file in the vendored folder, the name `cargo xtask web` hashes.
pub const THEME_NAME: &str = "theme-beesknees26.css";

/// The theme as tehas ships it. It names its fonts under `/fun/`, where a
/// factory serves them; a server here names them where it keeps them, with
/// [`theme_at`].
pub const THEME: &str = include_str!("../../../vendor/tehas/host/fun/theme-beesknees26.css");

/// How the theme names a font: `url("/fun/IBMPlexSans-400.woff2")`.
const FONT_URL: &str = "url(\"/fun/";

/// The theme with its fonts named under `dir`, which starts and ends with
/// `/`: `theme_at("/fonts/")` names `url("/fonts/IBMPlexSans-400.woff2")`.
pub fn theme_at(dir: &str) -> String {
    THEME.replace(FONT_URL, &format!("url(\"{dir}"))
}

/// The favicon, which is also the logo the pages draw.
pub const FAVICON: &[u8] = include_bytes!("../../../vendor/tehas/host/fun/favicon.svg");

/// The wordmark, "tehas" drawn in black and cropped to its glyphs, which the
/// pages' top bars draw beside the logo, sized by height.
pub const LOGOTYPE: &[u8] = include_bytes!("../../../vendor/tehas/host/fun/tehas-logotype.svg");

/// The type a font is served with.
pub const FONT_KIND: &str = "font/woff2";

/// Every font the release ships, by name.
pub const FONTS: [(&str, &[u8]); 6] = [
    (
        "IBMPlexSans-400.woff2",
        include_bytes!("../../../vendor/tehas/host/fun/IBMPlexSans-400.woff2"),
    ),
    (
        "IBMPlexSans-500.woff2",
        include_bytes!("../../../vendor/tehas/host/fun/IBMPlexSans-500.woff2"),
    ),
    (
        "IBMPlexSans-600.woff2",
        include_bytes!("../../../vendor/tehas/host/fun/IBMPlexSans-600.woff2"),
    ),
    (
        "IBMPlexSans-700.woff2",
        include_bytes!("../../../vendor/tehas/host/fun/IBMPlexSans-700.woff2"),
    ),
    (
        "IBMPlexMono-400.woff2",
        include_bytes!("../../../vendor/tehas/host/fun/IBMPlexMono-400.woff2"),
    ),
    (
        "IBMPlexMono-500.woff2",
        include_bytes!("../../../vendor/tehas/host/fun/IBMPlexMono-500.woff2"),
    ),
];

/// The fonts' licence, served beside them under this name.
pub const LICENCE_NAME: &str = "IBMPlex-OFL.txt";

/// The SIL Open Font License the fonts are under.
pub const LICENCE: &str = include_str!("../../../vendor/tehas/host/fun/IBMPlex-OFL.txt");

/// A font or the licence by its name, with the type it is served with. A
/// fixed list, so no name from a request reaches a file.
pub fn font_file(name: &str) -> Option<(&'static str, &'static [u8])> {
    if name == LICENCE_NAME {
        return Some(("text/plain; charset=utf-8", LICENCE.as_bytes()));
    }
    FONTS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, bytes)| (FONT_KIND, *bytes))
}

/// The dashboard's stylesheet's file in the vendored folder.
pub const BUSINESS_NAME: &str = "business.css";

/// The factory dashboard's stylesheet as tehas ships it.
pub const BUSINESS: &str = include_str!("../../../vendor/tehas/host/fun/business.css");

/// The selectors of the dashboard's rules the workshop's pages share, each
/// as the stylesheet writes it: the base, the top bar, the logo mark, the
/// panels and the foot. The pages' own stylesheet, `chat.css`, loads after
/// them and keeps only what differs.
pub const SHARED: [&str; 17] = [
    "*",
    "[hidden]",
    "html",
    "body",
    "a",
    "a:focus-visible, button:focus-visible",
    "h1, h2, h3, p",
    "b",
    ".topbar",
    ".mark",
    ".mark img",
    ".mark small",
    ".panel",
    ".panel-head",
    ".panel-head h2",
    ".panel-head > span",
    ".foot",
];

/// The top-level rules of `css` whose selectors are `selectors`, in the
/// order `css` has them, each as `css` writes it, one to a line. Rules inside
/// an at-rule, such as `@media`, are never taken: those are the dashboard's
/// own sizes for a narrow screen. A selector `css` has no rule for is an
/// error, so a release that renames one stops the gate rather than leaving
/// the pages without it.
pub fn pick(css: &str, selectors: &[&str]) -> Result<String, String> {
    let mut found = vec![false; selectors.len()];
    let mut out = String::new();
    for rule in top_level_rules(css)? {
        let Some((head, _)) = rule.split_once('{') else {
            continue;
        };
        let head = head.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(i) = selectors.iter().position(|s| *s == head) {
            if found[i] {
                return Err(format!("{head}: two rules"));
            }
            found[i] = true;
            out.push_str(rule.trim());
            out.push('\n');
        }
    }
    let missing: Vec<&str> = selectors
        .iter()
        .zip(&found)
        .filter(|(_, f)| !**f)
        .map(|(s, _)| *s)
        .collect();
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(format!("no rule for {}", missing.join(" | ")))
    }
}

/// The rules of `css` outside any at-rule block, comments left out, each
/// from its selector to its closing brace. A comment or string that holds a
/// brace would confuse this; the dashboard's stylesheet has neither in a
/// rule it shares, and [`pick`] fails on a selector it cannot find.
pub fn top_level_rules(css: &str) -> Result<Vec<&str>, String> {
    let mut rules = Vec::new();
    let mut depth = 0usize;
    let mut start = None;
    let mut at_rule = false;
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"/*") {
            let end = css[i + 2..]
                .find("*/")
                .ok_or("a comment that does not end")?;
            i += 2 + end + 2;
            continue;
        }
        let b = bytes[i];
        match b {
            b'{' => {
                if depth == 0 {
                    let from = start.unwrap_or(i);
                    at_rule = css[from..i].trim_start().starts_with('@');
                }
                depth += 1;
            }
            b'}' => {
                depth = depth.checked_sub(1).ok_or("a brace that closes nothing")?;
                // The rule ends here, taken or not.
                if depth == 0
                    && let Some(from) = start.take()
                    && !at_rule
                {
                    rules.push(&css[from..=i]);
                }
            }
            _ if depth == 0 && start.is_none() && !b.is_ascii_whitespace() => start = Some(i),
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return Err("a brace that does not close".into());
    }
    Ok(rules)
}

/// The dashboard's rules the workshop's pages share ([`SHARED`]), as the
/// pinned release writes them.
pub fn business() -> Result<String, String> {
    pick(BUSINESS, &SHARED)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The font names the theme's `url(...)`s give, in order.
    fn named(css: &str, dir: &str) -> Vec<String> {
        let at = format!("url(\"{dir}");
        css.match_indices(&at)
            .map(|(i, _)| {
                let rest = &css[i + at.len()..];
                rest[..rest.find('"').unwrap()].to_owned()
            })
            .collect()
    }

    #[test]
    fn every_font_the_theme_names_is_served() {
        let names = named(THEME, "/fun/");
        // A release that moved its fonts would leave every page on the
        // fallback faces: stop here rather than serve that.
        assert!(!names.is_empty(), "the theme names no font under /fun/");
        for name in &names {
            let (kind, bytes) = font_file(name).unwrap_or_else(|| panic!("{name} is not served"));
            assert_eq!(kind, FONT_KIND, "{name}");
            assert!(bytes.starts_with(b"wOF2"), "{name} is not a woff2 file");
        }
        for (name, _) in FONTS {
            assert!(
                names.iter().any(|n| n == name),
                "{name} is served but unused"
            );
        }
    }

    #[test]
    fn the_theme_names_its_fonts_where_a_server_keeps_them() {
        let moved = theme_at("/host/fonts/");
        assert!(!moved.contains(FONT_URL), "{moved}");
        assert_eq!(named(&moved, "/host/fonts/"), named(THEME, "/fun/"));
        // Only the font paths change.
        assert_eq!(moved.replace("url(\"/host/fonts/", FONT_URL), THEME);
    }

    #[test]
    fn the_licence_and_the_favicon_are_the_release_s() {
        assert!(LICENCE.contains("SIL Open Font License"));
        assert_eq!(
            font_file(LICENCE_NAME).map(|(k, _)| k),
            Some("text/plain; charset=utf-8")
        );
        assert!(FAVICON.starts_with(b"<svg"));
        assert!(LOGOTYPE.starts_with(b"<svg"));
        assert_eq!(font_file("../MANIFEST"), None);
        assert_eq!(font_file("theme-beesknees26.css"), None);
    }

    #[test]
    fn the_theme_name_is_the_vendored_file() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tehas/host/fun/");
        let on_disk = std::fs::read_to_string(format!("{path}{THEME_NAME}")).unwrap();
        assert_eq!(on_disk, THEME);
    }

    #[test]
    fn the_dashboard_rules_the_pages_share_are_all_there() {
        let picked = business().unwrap();
        assert_eq!(picked.matches('{').count(), SHARED.len(), "{picked}");
        // Each is the release's rule as it writes it, and nothing else of the
        // dashboard comes with them.
        for line in picked.lines() {
            assert!(BUSINESS.contains(line), "{line}");
        }
        for not in [".topbar nav", ".card", "table", ".state", "@media", ".wrap"] {
            assert!(
                !picked.lines().any(|l| l.starts_with(not)),
                "{not} in {picked}"
            );
        }
        assert!(picked.contains("background-image: var(--field-pattern);"));
    }

    #[test]
    fn pick_takes_top_level_rules_by_selector_and_leaves_media_rules() {
        let css = "/* a { x } */\na { color: red; }\n.b,\n.c { margin: 0; }\n\
                   @media (max-width: 600px) {\n  a { color: blue; }\n}\n.d { top: 0; }\n";
        assert_eq!(
            pick(css, &[".b, .c", "a"]).unwrap(),
            "a { color: red; }\n.b,\n.c { margin: 0; }\n"
        );
        assert_eq!(pick(css, &["a", ".e"]).unwrap_err(), "no rule for .e");
        assert!(pick("a { color: red; }\na { top: 0; }", &["a"]).is_err());
        assert!(pick("a { color: red;", &["a"]).is_err());
        assert!(pick("a { x } }", &["a"]).is_err());
        assert!(pick("/* open", &["a"]).is_err());
    }

    #[test]
    fn the_dashboard_name_is_the_vendored_file() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tehas/host/fun/");
        let on_disk = std::fs::read_to_string(format!("{path}{BUSINESS_NAME}")).unwrap();
        assert_eq!(on_disk, BUSINESS);
    }
}
