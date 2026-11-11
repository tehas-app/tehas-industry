//! The factory's look, as the pinned tehas release ships it: the theme, its
//! fonts and their licence, and the favicon, read from `vendor/tehas/host/fun`,
//! which only `cargo xtask tehas pull` writes. Every page of industry wears
//! them and no crate keeps a copy. What industry adds to the theme is its own
//! file, `crates/workshop/assets/theme-industry.css`.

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
        assert_eq!(font_file("../MANIFEST"), None);
        assert_eq!(font_file("theme-beesknees26.css"), None);
    }

    #[test]
    fn the_theme_name_is_the_vendored_file() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tehas/host/fun/");
        let on_disk = std::fs::read_to_string(format!("{path}{THEME_NAME}")).unwrap();
        assert_eq!(on_disk, THEME);
    }
}
