//! The words of `tehas plugin review` that are rules: what each ask lets a
//! plugin do (docs/specs/2026-11-21-plugins-security.md, "Capabilities"),
//! what changed between two manifests, whether the model's endpoint is on
//! this host, and the grants line to write.

use super::manifest::BYTES_MAX;
use super::{ask_v2, grants_setting, Cap, Grants};
use serde_json::Value;

/// One row of the capability table: the capability as a grant writes it,
/// and what it lets the plugin do, as a person weighs it.
pub struct Row {
    pub word: &'static str,
    pub does: &'static str,
}

/// The one capability table (plugin specification 1.0.0, the v3 part, "One
/// release, one manifest"). `tehas plugin review` prints from it, and the
/// manual's page `host/docs/plugins.md` holds it as [`markdown`] writes it.
/// A new capability is a new row here.
pub const TABLE: [Row; 11] = [
    Row { word: "view", does: "its /out is served behind the sign-in, and a view in the plugins menu that opens in the dock: everyone the sign-in lets in sees it" },
    Row { word: "view:<id>", does: "one of its views, the part of its /out at that view's path, is served behind the sign-in and opens from the plugins menu: everyone the sign-in lets in sees it" },
    Row { word: "menu", does: "its granted views are listed in the plugins menu of the front page, by its name and their labels, each in the dock or a new tab: names and labels are public, as live/ is" },
    Row { word: "product", does: "reads all of the product's code, read only, in every run" },
    Row { word: "model:<tokens>", does: "chat completions through a socket, up to the tokens of the grant a run" },
    Row { word: "model:images", does: "images in its model requests, each carried in the request and never fetched: what it sends of the product's pages goes to the model" },
    Row { word: "action:<id>", does: "a button in the view: a signed-in person asks for a refresh" },
    Row { word: "hook:after:change.offered", does: "a run on each change a cycle offers for review, the event change.offered; its summary is on the pull request for every reader of the repository" },
    Row { word: "skill:<id>", does: "its text from the pinned commit goes into the chats' instructions" },
    Row { word: "needs:<name>", does: "runs only while the named plugin is ready, and its chat gets the skills that plugin grants to a plugin's chat; it grants the other plugin nothing" },
    Row { word: "tool:<id>", does: "the chats it names may call it: each call is a run with the caller's arguments and the plugin's /state read only, and its answer goes to the model" },
];

/// The row of a capability.
pub fn row(cap: &Cap) -> &'static Row {
    let at = match cap {
        Cap::View => 0,
        Cap::ViewOf(_) => 1,
        Cap::Menu => 2,
        Cap::Product => 3,
        Cap::Model => 4,
        Cap::ModelImages => 5,
        Cap::Action(_) => 6,
        Cap::Hook { .. } => 7,
        Cap::Skill(_) => 8,
        Cap::Needs(_) => 9,
        Cap::Tool(_) => 10,
    };
    &TABLE[at]
}

/// What a capability lets the plugin do, as a person weighs it.
pub fn does(cap: &Cap) -> &'static str {
    row(cap).does
}

/// What stands for the sentence of an ask no grants line takes.
pub const NOT_GRANTABLE: &str = "not grantable in this release";

/// The sentence of the ask `word`, or [`NOT_GRANTABLE`].
pub fn does_ask(word: &str) -> &'static str {
    ask_v2(word).map_or(NOT_GRANTABLE, |c| does(&c))
}

/// What a person is told of the asks that [`grants_line`] leaves out. None:
/// it holds them all.
pub fn left_out(asks: &[String]) -> Option<String> {
    let out: Vec<&str> = asks
        .iter()
        .filter(|a| ask_v2(a).is_err())
        .map(String::as_str)
        .collect();
    (!out.is_empty()).then(|| {
        format!(
            "the grants line leaves out {}: {NOT_GRANTABLE}, and a plugin with an ask that is not granted is refused",
            out.join(", ")
        )
    })
}

/// The table as the manual holds it.
pub fn markdown() -> String {
    let mut out = String::from("| Capability | What it lets the plugin do |\n| --- | --- |\n");
    for r in &TABLE {
        let mut does = r.does.to_string();
        if let Some(first) = does.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        out.push_str(&format!("| `{}` | {does} |\n", r.word));
    }
    out
}

/// The warning of a view that shows what came of the code.
pub const VIEW_AND_PRODUCT: &str = "view and product together: the view shows what the plugin made of the code, and a page can still navigate away with data in its address";

/// The warnings of a set of asks.
pub fn warnings(asks: &[String]) -> Vec<String> {
    let has = |w: &str| asks.iter().any(|a| a == w);
    let mut out = Vec::new();
    if has("view") && has("product") {
        out.push(VIEW_AND_PRODUCT.to_string());
    }
    out
}

/// The host of an http or https address, in lower case, without its port or
/// the brackets of an IPv6 address. None: no such address.
pub fn url_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Whether `host` is this host: a loopback name or address, or one of
/// `names`, the host's own.
pub fn is_here(host: &str, names: &[String]) -> bool {
    let host = host.trim_end_matches('.');
    host == "localhost"
        || host.ends_with(".localhost")
        || host == "::1"
        || host.starts_with("127.")
        || names.iter().any(|n| n.eq_ignore_ascii_case(host))
}

/// The most tokens a run may be granted, as the grants line reads them.
const TOKENS_MAX: u64 = 999_999_999;

/// A number of tokens as a grants line takes it: whole, from 1 to
/// 999999999.
pub fn tokens(word: &str) -> Option<u64> {
    if !word.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let line = format!("{} model:{word}", "0".repeat(40));
    crate::grants(&line).ok()?.tokens
}

/// What the manifest's asks say of the model's tokens. None: no ask for the
/// model. Some(None): one that names no number a grant can hold. Two numbers
/// are one grant, so the lower one is the ask.
pub fn tokens_asked(asks: &[String]) -> Option<Option<u64>> {
    let mut of_model = asks
        .iter()
        .filter(|a| ask_v2(a) == Ok(Cap::Model))
        .peekable();
    of_model.peek()?;
    let named = of_model.filter_map(|a| a.strip_prefix("model:"));
    // One too long for a number is more than any grant holds.
    let numbers = named.map(|n| n.parse().unwrap_or(TOKENS_MAX).min(TOKENS_MAX));
    Some(numbers.filter(|n| *n > 0).min())
}

/// The grants line that grants every ask of a manifest at `commit`. The
/// model's tokens are the lower of the ask and those of `current`, so a line
/// never raises what a person gave. With neither it is `model:<tokens>`, a
/// number the person chooses.
pub fn grants_line(name: &str, commit: &str, asks: &[String], current: Option<&Grants>) -> String {
    let asked = tokens_asked(asks).flatten();
    let had = current.and_then(|g| g.tokens);
    let given = asked.into_iter().chain(had).min();
    let mut words = vec![commit.to_string()];
    for a in asks {
        let word = match ask_v2(a) {
            Ok(Cap::Model) => match given {
                Some(n) => format!("model:{n}"),
                None => "model:<tokens>".to_string(),
            },
            Ok(cap) => cap.ask(),
            Err(_) => continue,
        };
        // Two token counts are one grant, and a line that holds it twice is
        // refused.
        if !words.contains(&word) {
            words.push(word);
        }
    }
    format!("{}=\"{}\"", grants_setting(name), words.join(" "))
}

/// A manifest as its JSON says it, held to no rule yet: its asks, and its
/// fields to compare with another's.
#[derive(Default)]
pub(crate) struct Said {
    asks: Vec<String>,
    fields: serde_json::Map<String, Value>,
}

/// What one manifest asks and says that another did not.
pub(crate) struct Changed {
    pub added: Vec<String>,
    pub dropped: Vec<String>,
    /// Each field but the asks, a line each.
    pub other: Vec<String>,
}

impl Said {
    /// The manifest of `bytes`. Err: over the size of one, or no JSON
    /// object, as words that follow "the manifest".
    pub(crate) fn read(bytes: &[u8]) -> Result<Said, String> {
        if bytes.len() > BYTES_MAX {
            return Err(format!("is over {BYTES_MAX} bytes"));
        }
        match serde_json::from_slice(bytes) {
            Ok(Value::Object(fields)) => Ok(Said::of(&fields)),
            Ok(_) => Err("is not a JSON object".to_string()),
            Err(e) => Err(format!("is not JSON: {e}")),
        }
    }

    fn of(fields: &serde_json::Map<String, Value>) -> Said {
        let asks = fields.get("asks").and_then(|a| a.as_array());
        Said {
            asks: asks
                .into_iter()
                .flatten()
                .filter_map(|w| w.as_str().map(str::to_string))
                .collect(),
            fields: fields.clone(),
        }
    }

    /// The text of the field `key`, when it is one.
    pub(crate) fn text(&self, key: &str) -> Option<&str> {
        self.fields.get(key)?.as_str()
    }

    /// What changed from `self` to `new`: the asks as they stand there, the
    /// fields' lines safe to print.
    pub(crate) fn changed(&self, new: &Said) -> Changed {
        let but = |a: &Said, b: &Said| -> Vec<String> {
            a.asks
                .iter()
                .filter(|w| !b.asks.contains(w))
                .cloned()
                .collect()
        };
        let (o, n) = (&self.fields, &new.fields);
        let mut keys: Vec<&String> = o.keys().chain(n.keys()).filter(|k| *k != "asks").collect();
        keys.sort();
        keys.dedup();
        let mut other = Vec::new();
        for k in keys {
            let key = super::shown(k, super::is_key(k));
            match (o.get(k), n.get(k)) {
                (Some(a), Some(b)) if a != b => other.push(format!("{key} changed")),
                (Some(_), None) => other.push(format!("{key} is gone")),
                (None, Some(_)) => other.push(format!("{key} is new")),
                _ => {}
            }
        }
        Changed {
            added: but(new, self),
            dropped: but(self, new),
            other,
        }
    }
}

/// What changed from the manifest `old` to `new`, both as JSON: the asks
/// added and dropped, then each other field that changed, by name.
pub fn changes(old: &Value, new: &Value) -> Vec<String> {
    let said = |m: &Value| m.as_object().map(Said::of).unwrap_or_default();
    let c = said(old).changed(&said(new));
    let ask = |a: &str| super::shown(a, super::is_ask_shape(a));
    let added = c.added.iter();
    let dropped = c.dropped.iter();
    added
        .map(|a| format!("asks for {}, which the pin does not", ask(a)))
        .chain(dropped.map(|a| format!("no longer asks for {}", ask(a))))
        .chain(c.other)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const C: &str = "0123456789abcdef0123456789abcdef01234567";

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_capability_has_one_row_of_the_table_and_every_row_one_capability() {
        let caps = [
            Cap::View,
            Cap::ViewOf("map".into()),
            Cap::Menu,
            Cap::Product,
            Cap::Model,
            Cap::ModelImages,
            Cap::Action("refresh".into()),
            Cap::HOOK,
            Cap::Skill("grill".into()),
            Cap::Needs("specs".into()),
            Cap::Tool("find-doc".into()),
        ];
        let words: Vec<&str> = caps.iter().map(|c| row(c).word).collect();
        assert_eq!(words, TABLE.iter().map(|r| r.word).collect::<Vec<_>>());
        for cap in &caps {
            assert!(!does(cap).is_empty());
            // The row's word is the grant's, with a placeholder for its value.
            let front = row(cap).word.split('<').next().unwrap();
            assert!(
                cap.ask().starts_with(front.trim_end_matches(':')),
                "{}",
                cap.ask()
            );
        }
    }

    #[test]
    fn the_manual_holds_the_table_as_review_prints_it() {
        let page = include_str!("../../../host/docs/plugins.md");
        assert!(
            page.contains(&markdown()),
            "host/docs/plugins.md: replace its capability table with\n{}",
            markdown()
        );
    }

    #[test]
    fn a_view_of_the_product_is_warned_of() {
        assert_eq!(warnings(&words(&["view", "product"])), [VIEW_AND_PRODUCT]);
        assert!(warnings(&words(&["view", "model"])).is_empty());
        assert!(warnings(&words(&["product"])).is_empty());
    }

    #[test]
    fn the_host_of_an_address_is_read_without_its_port_or_user() {
        let h = |u: &str| url_host(u);
        assert_eq!(h("http://127.0.0.1:8080/v1"), Some("127.0.0.1".into()));
        assert_eq!(h("https://LLM.example/v1"), Some("llm.example".into()));
        assert_eq!(h("http://[::1]:11434/v1"), Some("::1".into()));
        assert_eq!(h("http://u:p@gpu-box:80"), Some("gpu-box".into()));
        assert_eq!(h("ftp://x"), None);
        assert_eq!(h("http:///v1"), None);
    }

    #[test]
    fn loopback_and_the_hosts_own_names_are_here() {
        let names = words(&["tehas-tehas"]);
        for here in [
            "localhost",
            "127.0.0.1",
            "127.1.2.3",
            "::1",
            "tehas-tehas",
            "TEHAS-TEHAS.",
        ] {
            assert!(is_here(here, &names), "{here}");
        }
        for away in ["llm.example", "203.0.113.5", "128.0.0.1", "tehas"] {
            assert!(!is_here(away, &names), "{away}");
        }
    }

    /// The line a person is told to write is one the reader takes, for two
    /// token counts too, and what it leaves out is named.
    #[test]
    fn the_grants_line_is_taken_and_what_it_leaves_out_is_named() {
        let asks = words(&["model:5", "model:6", "every:1h", "product", "issue:draft"]);
        let g = crate::grants(&format!("{C} model:7")).unwrap();
        assert_eq!(
            grants_line("demo", C, &asks, Some(&g)),
            format!("TEHAS_PLUGIN_GRANTS_DEMO=\"{C} model:5 product\"")
        );
        assert!(crate::grants(&format!("{C} model:7 product")).is_ok());
        let said = left_out(&asks).unwrap();
        assert!(
            said.contains("leaves out every:1h, issue:draft: not grantable"),
            "{said}"
        );
        assert_eq!(left_out(&words(&["model:5", "product"])), None);
        assert_eq!(does_ask("every:1h"), NOT_GRANTABLE);
        assert_eq!(does_ask("product"), does(&Cap::Product));
    }

    /// The lower of the ask and what was given, and never a number that the
    /// reader of the line refuses.
    #[test]
    fn the_tokens_are_never_more_than_asked_or_given() {
        for (asks, had, is) in [
            (&["model:9"][..], None, "model:9"),
            (&["model:9"], Some(5), "model:5"),
            (&["model:9"], Some(12), "model:9"),
            (&["model:9", "model:7"], None, "model:7"),
            (&["model:0", "model:7"], Some(12), "model:7"),
            (&["model"], Some(12), "model:12"),
            (&["model"], None, "model:<tokens>"),
            (&["model:0"], None, "model:<tokens>"),
            (&["model:99999999999999999999999"], None, "model:999999999"),
        ] {
            let g = had.map(|n| crate::grants(&format!("{C} model:{n}")).unwrap());
            let line = grants_line("demo", C, &words(asks), g.as_ref());
            assert_eq!(line, format!("TEHAS_PLUGIN_GRANTS_DEMO=\"{C} {is}\""));
        }
        assert_eq!(tokens_asked(&words(&["product", "model:images"])), None);
        assert_eq!(tokens_asked(&words(&["model"])), Some(None));
        assert_eq!(tokens("5"), Some(5));
        for bad in ["", "0", "05", "+5", "5 product", "1000000000"] {
            assert_eq!(tokens(bad), None, "{bad}");
        }
        assert_eq!(tokens_asked(&words(&["model:9"])), Some(Some(9)));
    }

    #[test]
    fn the_grants_line_grants_each_ask_and_keeps_the_tokens_given() {
        let asks = words(&["view", "product", "model", "action:refresh"]);
        assert_eq!(
            grants_line("floorplan", C, &asks, None),
            format!(
                "TEHAS_PLUGIN_GRANTS_FLOORPLAN=\"{C} view product model:<tokens> action:refresh\""
            )
        );
        let g = super::super::grants(&format!("{} model:2000000", "f".repeat(40))).unwrap();
        assert_eq!(
            grants_line("floorplan", C, &words(&["model"]), Some(&g)),
            format!("TEHAS_PLUGIN_GRANTS_FLOORPLAN=\"{C} model:2000000\"")
        );
    }

    #[test]
    fn a_change_of_the_manifest_names_the_asks_and_the_fields() {
        let old =
            json!({"plugin": 1, "label": "Floorplan", "asks": ["view", "product"], "timeout": 60});
        let new = json!({"plugin": 1, "label": "Map", "asks": ["product", "model"], "hooks": []});
        assert_eq!(
            changes(&old, &new),
            [
                "asks for model, which the pin does not",
                "no longer asks for view",
                "hooks is new",
                "label changed",
                "timeout is gone",
            ]
        );
        assert!(changes(&old, &old).is_empty());
    }

    /// An ask and a key of a manifest show quoted and cut in what changed.
    #[test]
    fn what_changed_shows_a_manifest_s_words_cut() {
        let long = format!("\u{1b}[2J\u{202e}{}\u{200b}", "x".repeat(200));
        let old = json!({"asks": [long.clone()], long.clone(): 1});
        let new = json!({"asks": [format!("view{long}")], format!("k{long}"): 1});
        let said = changes(&old, &new);
        let mut bad: Vec<String> = said.iter().filter_map(|w| crate::unruly(w)).collect();
        if said.len() != 4 {
            bad.push(format!("{said:?}"));
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
