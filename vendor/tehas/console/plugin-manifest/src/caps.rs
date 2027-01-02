//! The names of a plugin, the capabilities and the grants line: the grammar
//! the settings' rules, the manifest's reader and `tehas plugin` share.

use crate::shapes::{commit_id, is_count};
use crate::shown::{is_ask_shape, shown};
use tehas_ports::events::{Name, When};

/// The front of the grants settings, one per plugin:
/// `TEHAS_PLUGIN_GRANTS_<NAME>`, the name in upper case.
pub const GRANTS: &str = "TEHAS_PLUGIN_GRANTS_";
/// The longest plugin name.
pub const NAME_MAX: usize = 12;
/// The longest action id.
pub const ACTION_MAX: usize = 16;
/// The longest a skill's id may be.
pub const SKILL_MAX: usize = 64;

/// Why a grant or an ask of a later tehas is refused.
const V2: &str = "is reserved for plugins v2";

/// A plugin's name: `a-z` and `0-9`, a letter first, 1 to 12 characters.
pub fn is_name(s: &str) -> bool {
    (1..=NAME_MAX).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// An action's, a view's or a tool's id: `a-z` and `-`, 1 to 16 characters.
pub fn is_action_id(s: &str) -> bool {
    (1..=ACTION_MAX).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

/// A skill's id, the name of its folder: a name of the Agent Skills
/// specification (#5728), 1 to 64 characters of `a-z`, `0-9` and `-`, with
/// no hyphen first, last or beside another. An id of the form read before,
/// [`is_action_id`], is still one.
pub fn is_skill_id(s: &str) -> bool {
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    is_action_id(s) || (s.len() <= SKILL_MAX && s.split('-').all(word))
}

/// The grants setting of the plugin `name`.
pub fn grants_setting(name: &str) -> String {
    format!("{GRANTS}{}", name.to_ascii_uppercase())
}

/// A capability, as a grant or an ask names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cap {
    View,
    Product,
    Model,
    Action(String),
    /// A hook on an event, `hook:<when>:<event>`. 2.0 takes one,
    /// [`Cap::HOOK`].
    Hook {
        when: When,
        name: Name,
    },
    /// A skill's text in the chats, read from the pinned commit.
    Skill(String),
    /// Another plugin this one needs, and its skills (the v3 part).
    Needs(String),
    /// Image parts in the run's model requests (the v3 part).
    ModelImages,
    /// A tool the chats may call, a run of its own each call.
    Tool(String),
    /// One view of `views`, by its id (the v2 menu part).
    ViewOf(String),
    /// Its views in the plugins menu (the v2 menu part).
    Menu,
}

impl Cap {
    /// The one hook 2.0 takes, `hook:after:change.offered`: after a cycle
    /// offered a change.
    pub const HOOK: Cap = Cap::Hook {
        when: When::After,
        name: Name::ChangeOffered,
    };

    /// The word of an ask: `model` without its tokens.
    pub fn ask(&self) -> String {
        match self {
            Cap::View => "view".to_string(),
            Cap::Product => "product".to_string(),
            Cap::Model => "model".to_string(),
            Cap::Action(id) => format!("action:{id}"),
            Cap::Hook { when, name } => format!("hook:{}", point(*when, *name)),
            Cap::Skill(id) => format!("skill:{id}"),
            Cap::Needs(name) => format!("needs:{name}"),
            Cap::ViewOf(id) => format!("view:{id}"),
            Cap::Menu => "menu".to_string(),
            Cap::ModelImages => "model:images".to_string(),
            Cap::Tool(id) => format!("tool:{id}"),
        }
    }

    /// Whether the capability needs a run, and so an image. A skill is text
    /// tehas reads from the commit, and a need is a relation between plugins.
    pub fn needs_run(&self) -> bool {
        !matches!(self, Cap::Skill(_) | Cap::Needs(_))
    }
}

/// The word of a side of an event, as a hook's grant and `at` write it.
pub fn side(when: When) -> &'static str {
    match when {
        When::After => "after",
        When::Before => "before",
    }
}

/// A hook's point, as a manifest's `at` names it: `after:change.offered`.
pub fn point(when: When, name: Name) -> String {
    format!("{}:{}", side(when), name.as_str())
}

/// The 1.x word of the one hook, refused with no alias.
const OLD_HOOK: &str = "hook:after:work";

/// The merge: a gate whose only policy in 2.x is a person. A later release
/// may open it behind an explicit owner setting.
const MERGE: &str = "merge";

/// Whether a word is a capability of a later tehas. `answer:<kind>` comes in
/// 2.1: one plugin per kind, and a person's answer wins. `phase:<id>` is the
/// other held grant family of vetted `held`: its policy is pass or hold, and
/// it is no word of a manifest.
fn reserved(word: &str) -> bool {
    ["gate:", "net:", "hook:", "answer:", "phase:"]
        .iter()
        .any(|front| word.starts_with(front))
        || matches!(word, "factory-read" | "factory-sessions" | MERGE)
}

/// The capability of one word. `granted` is whether it is a grant, which
/// names the model's tokens, or an ask, which does not. Ok holds the tokens
/// of a model grant.
fn cap(word: &str, granted: bool) -> Result<(Cap, Option<u64>), String> {
    let plain = match word {
        "view" => Some(Cap::View),
        "menu" => Some(Cap::Menu),
        "product" => Some(Cap::Product),
        w if w == Cap::HOOK.ask() => Some(Cap::HOOK),
        _ => None,
    };
    if let Some(cap) = plain {
        return Ok((cap, None));
    }
    if word == "model" {
        return if granted {
            Err("model is granted with its tokens a run, as model:<tokens>".to_string())
        } else {
            Ok((Cap::Model, None))
        };
    }
    if word == "model:images" {
        return Ok((Cap::ModelImages, None));
    }
    if let Some(tokens) = word.strip_prefix("model:") {
        if !granted {
            return Err(format!(
                "{word}: a manifest asks for model; the tokens are the grant's"
            ));
        }
        let n = tokens
            .parse::<u64>()
            .ok()
            .filter(|_| is_count(tokens) && tokens != "0");
        return match n {
            Some(n) => Ok((Cap::Model, Some(n))),
            None => Err(format!(
                "{word}: the tokens are a whole number from 1 to 999999999"
            )),
        };
    }
    if let Some(id) = word.strip_prefix("action:") {
        return if is_action_id(id) {
            Ok((Cap::Action(id.to_string()), None))
        } else {
            Err(format!(
                "{word}: an action's id is 1 to 16 characters of a-z and -"
            ))
        };
    }
    if let Some(id) = word.strip_prefix("view:") {
        return if is_action_id(id) {
            Ok((Cap::ViewOf(id.to_string()), None))
        } else {
            Err(format!(
                "{word}: a view's id is 1 to 16 characters of a-z and -"
            ))
        };
    }
    if let Some(id) = word.strip_prefix("skill:") {
        return if is_skill_id(id) {
            Ok((Cap::Skill(id.to_string()), None))
        } else {
            Err(format!(
                "{word}: a skill's id is 1 to {SKILL_MAX} characters of a-z, 0-9 and single hyphens, none first or last"
            ))
        };
    }
    if let Some(id) = word.strip_prefix("tool:") {
        return if is_action_id(id) {
            Ok((Cap::Tool(id.to_string()), None))
        } else {
            Err(format!(
                "{word}: a tool's id is 1 to 16 characters of a-z and -"
            ))
        };
    }
    if let Some(name) = word.strip_prefix("needs:") {
        return if is_name(name) {
            Ok((Cap::Needs(name.to_string()), None))
        } else {
            Err(format!(
                "{word}: a plugin's name is 1 to 12 characters of a-z and 0-9, a letter first"
            ))
        };
    }
    if word == OLD_HOOK {
        return Err(format!("{word}: the word is now {}", Cap::HOOK.ask()));
    }
    if word == MERGE {
        return Err(format!(
            "{word} is reserved: the merge is a person's, and no plugin is granted it in this release"
        ));
    }
    let shown = shown(word, is_ask_shape(word));
    if reserved(word) {
        return Err(format!("{shown} {V2}"));
    }
    Err(format!("{shown} is no capability of plugins v1"))
}

/// The capability an ask names, or why the word is refused.
pub fn ask(word: &str) -> Result<Cap, String> {
    cap(word, false).map(|(cap, _)| cap)
}

/// The capability an ask of a 2.2 manifest names. Its model ask carries the
/// token budget of a run (`model:<tokens>`, standard §5 `:220`), where the
/// 1.x parser knows the tokens only on a grant: the ask names the budget,
/// the grant gives it. Every other word, `model:images` among them, keeps
/// the meaning the 1.x parser gives it.
pub fn ask_v2(word: &str) -> Result<Cap, String> {
    if let Some(tokens) = word.strip_prefix("model:") {
        if !tokens.is_empty() && tokens.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(Cap::Model);
        }
    }
    ask(word)
}

/// A grants line: the commit it is for and what it grants there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grants {
    pub commit: String,
    pub caps: Vec<Cap>,
    /// The tokens a run of `model:<tokens>`.
    pub tokens: Option<u64>,
    /// The words as the line gave them.
    pub words: Vec<String>,
}

/// Why the word `at` of a grants line is refused, `why` as [`cap`] says it. The line is a
/// person's, who can have put a secret there, so the word is said only where it is one of
/// a grant or shorter than any secret that the mask holds. Else its place is said, and
/// its front with it.
fn told(word: &str, why: String, at: usize, fault: &str) -> String {
    const FRONTS: [&str; 11] = [
        "model", "action", "view", "skill", "tool", "needs", "gate", "net", "hook", "answer",
        "phase",
    ];
    const KNOWN: [&str; 7] = ["hook", "gate", "before", "after", "work", "merge", "verify"];
    const SHORT: usize = 8;
    let split = word
        .split_once(':')
        .filter(|(front, _)| FRONTS.contains(front));
    let known = matches!(word, "factory-read" | "factory-sessions")
        || word.split(':').all(|part| KNOWN.contains(&part));
    if known || word.len() < SHORT || split.is_some_and(|(_, id)| id.len() < SHORT) {
        return why;
    }
    // What is said of the front with nothing behind it that could be meant.
    match split.map(|(front, _)| cap(&format!("{front}:.."), true)) {
        Some(Err(why)) if !fault.ends_with("twice") => format!("grant {at}, {why}"),
        _ => format!("grant {at} {fault}"),
    }
}

/// `TEHAS_PLUGIN_GRANTS_<NAME>`: the commit, then the grants, one space
/// apart. Err is why, as the load says it.
pub fn grants(value: &str) -> Result<Grants, String> {
    let mut words = value.split(' ');
    let commit = words.next().unwrap_or_default();
    if !commit_id(commit) {
        return Err(
            "expected the plugin's whole commit, 40 lower-case hex digits, then its grants separated by single spaces"
                .to_string(),
        );
    }
    let mut out = Grants {
        commit: commit.to_string(),
        caps: Vec::new(),
        tokens: None,
        words: Vec::new(),
    };
    for (at, word) in words.enumerate() {
        if word.is_empty() {
            return Err("expected grants separated by single spaces".to_string());
        }
        let (cap, tokens) = cap(word, true)
            .map_err(|why| told(word, why, at + 1, "is no capability of plugins v1"))?;
        if out.caps.contains(&cap) {
            let twice = format!("{} is granted twice", cap.ask());
            return Err(told(word, twice, at + 1, "is granted twice"));
        }
        out.caps.push(cap);
        out.tokens = out.tokens.or(tokens);
        out.words.push(word.to_string());
    }
    Ok(out)
}

/// What a manifest's asks come to against a plugin's grants and its pin.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Compared {
    /// The grants are for a commit other than the pin's, so they grant
    /// nothing.
    pub other_commit: bool,
    /// Asks of v1 that are not granted.
    pub missing: Vec<String>,
    /// Asks of a later tehas, each with why.
    pub reserved: Vec<String>,
    /// Asks that are no capability at all, each with why.
    pub unknown: Vec<String>,
    /// Grants the manifest does not ask for, which give nothing.
    pub unasked: Vec<String>,
}

impl Compared {
    /// Whether the plugin may run: every ask granted, nothing reserved.
    pub fn granted(&self) -> bool {
        !self.other_commit
            && self.missing.is_empty()
            && self.reserved.is_empty()
            && self.unknown.is_empty()
    }

    /// Each reason the plugin is refused, in the words `tehas plugin` says.
    pub fn refusals(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.other_commit {
            out.push("the grants are for another commit".to_string());
        }
        out.extend(self.reserved.iter().cloned());
        out.extend(self.unknown.iter().cloned());
        out.extend(
            self.missing
                .iter()
                .map(|a| format!("{a} is asked and not granted")),
        );
        out
    }
}

/// The asks of a manifest, as words, against a plugin's grants (None: no
/// grants line) at the commit `pin`.
pub fn compare(asks: &[String], grants: Option<&Grants>, pin: &str) -> Compared {
    let mut out = Compared::default();
    let given: &[Cap] = match grants {
        Some(g) if g.commit == pin => &g.caps,
        Some(_) => {
            out.other_commit = true;
            &[]
        }
        None => &[],
    };
    let mut asked = Vec::new();
    for word in asks {
        match ask_v2(word) {
            Ok(cap) => {
                if !given.contains(&cap) {
                    out.missing.push(cap.ask());
                }
                asked.push(cap);
            }
            Err(why) if reserved(word) => out.reserved.push(why),
            Err(why) => out.unknown.push(why),
        }
    }
    if let Some(g) = grants.filter(|g| g.commit == pin) {
        for (cap, word) in g.caps.iter().zip(&g.words) {
            if !asked.contains(cap) {
                out.unasked.push(word.clone());
            }
        }
    }
    out
}

/// Whether the turning-on click never gives `word`, of the narrowing of
/// decision 28 (operator spec part 4, "Except grants on a person's
/// path"). The held families are the gate grant `hook:before:<event>`,
/// whose policy the admin chooses; the phase grant `phase:<id>`, whose
/// policy is pass or hold; and the answer grant `answer:<kind>`. Each
/// needs the admin's own grant and is listed apart under "needs your
/// grant". A `hook:after:` grant is ordinary and not held. The shape of
/// each family is `grant::check`'s own arms: the word must read as that
/// family's grant there before its front and, for a hook, its when
/// decide. So the two read one grammar by that call. A word that
/// `grant::check` refuses is no grant: this holds nothing for it, and
/// `grants_at_turn_on` of tehas-core refuses it at its own edge, so it is neither
/// given by the click nor listed under "needs your grant". The load
/// keeps the entry whatever its grant words are; this edge is what
/// refuses them.
pub fn held(word: &str) -> bool {
    let Some((front, _)) = word.split_once(':') else {
        return false;
    };
    if crate::grant::check(word).is_err() {
        return false;
    }
    match front {
        "phase" | "answer" => true,
        "hook" => word.starts_with("hook:before:"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shown::unruly;

    const C: &str = "0123456789abcdef0123456789abcdef01234567";
    const D: &str = "89abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_name_is_a_letter_then_letters_and_digits_up_to_twelve() {
        for good in ["a", "floorplan", "a1", "abcdefghijkl"] {
            assert!(is_name(good), "{good}");
        }
        for bad in [
            "",
            "1a",
            "Floorplan",
            "floor-plan",
            "abcdefghijklm",
            "a_b",
            "ä",
        ] {
            assert!(!is_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_grants_line_is_a_commit_then_the_grants_of_v1() {
        let g = grants(&format!(
            "{C} view product model:2000000 action:refresh hook:after:change.offered"
        ))
        .unwrap();
        assert_eq!(g.commit, C);
        assert_eq!(
            g.caps,
            [
                Cap::View,
                Cap::Product,
                Cap::Model,
                Cap::Action("refresh".into()),
                Cap::HOOK
            ]
        );
        assert_eq!(g.tokens, Some(2_000_000));
        assert_eq!(grants(C).unwrap().caps, []);
    }

    #[test]
    fn a_grants_line_that_breaks_a_rule_is_refused_with_why() {
        let commit = "expected the plugin's whole commit, 40 lower-case hex digits, then its grants separated by single spaces";
        for bad in [
            "",
            "view",
            "0123456 view",
            &format!("{} view", C.to_uppercase()),
        ] {
            assert_eq!(grants(bad).unwrap_err(), commit, "{bad:?}");
        }
        let cases = [
            (
                "view  product",
                "expected grants separated by single spaces",
            ),
            ("view ", "expected grants separated by single spaces"),
            ("view view", "view is granted twice"),
            ("model:1 model:2", "model is granted twice"),
            (
                "model",
                "model is granted with its tokens a run, as model:<tokens>",
            ),
            (
                "model:0",
                "model:0: the tokens are a whole number from 1 to 999999999",
            ),
            (
                "model:01",
                "model:01: the tokens are a whole number from 1 to 999999999",
            ),
            (
                "model:1000000000",
                "grant 1, model:..: the tokens are a whole number from 1 to 999999999",
            ),
            (
                "action:Refresh",
                "action:Refresh: an action's id is 1 to 16 characters of a-z and -",
            ),
            (
                "action:",
                "action:: an action's id is 1 to 16 characters of a-z and -",
            ),
            ("secrets", "secrets is no capability of plugins v1"),
            ("View", "\"View\" is no capability of plugins v1"),
        ];
        for (line, why) in cases {
            assert_eq!(grants(&format!("{C} {line}")).unwrap_err(), why, "{line}");
        }
    }

    #[test]
    fn model_images_is_its_own_grant_beside_the_tokens() {
        let g = grants(&format!("{C} model:2000000 model:images")).unwrap();
        assert_eq!(g.caps, [Cap::Model, Cap::ModelImages]);
        assert_eq!(g.tokens, Some(2_000_000));
        assert_eq!(ask("model:images"), Ok(Cap::ModelImages));
        assert_eq!(Cap::ModelImages.ask(), "model:images");
        assert!(Cap::ModelImages.needs_run());
        assert!(grants(&format!("{C} model:images model:images")).is_err());
    }

    #[test]
    fn a_skill_is_granted_and_asked_by_its_id_and_needs_no_run() {
        let g = grants(&format!("{C} skill:grill skill:to-spec")).unwrap();
        assert_eq!(
            g.caps,
            [Cap::Skill("grill".into()), Cap::Skill("to-spec".into())]
        );
        assert_eq!(ask("skill:grill"), Ok(Cap::Skill("grill".into())));
        assert_eq!(Cap::Skill("grill".into()).ask(), "skill:grill");
        for bad in [
            "skill:",
            "skill:Grill",
            "skill:a_b",
            "skill:grill--with-every-word",
            "skill:-2",
            "skill:greet2-",
            &format!("skill:{}", "a".repeat(65)),
        ] {
            assert_eq!(
                ask(bad).unwrap_err(),
                format!("{bad}: a skill's id is 1 to 64 characters of a-z, 0-9 and single hyphens, none first or last")
            );
        }
        // The names of the Agent Skills specification, and the ids before it.
        for id in [
            "greet2",
            "2",
            "a-skill-of-17-char",
            &"a".repeat(64),
            "-a",
            "a--b",
        ] {
            assert_eq!(ask(&format!("skill:{id}")), Ok(Cap::Skill(id.into())));
        }
        assert!(!Cap::Skill("grill".into()).needs_run());
        for cap in [
            Cap::View,
            Cap::Product,
            Cap::Model,
            Cap::Action("refresh".into()),
            Cap::HOOK,
        ] {
            assert!(cap.needs_run(), "{cap:?}");
        }
    }

    #[test]
    fn a_tool_is_granted_and_asked_by_its_id_and_needs_a_run() {
        let g = grants(&format!("{C} tool:find-doc tool:grep")).unwrap();
        assert_eq!(
            g.caps,
            [Cap::Tool("find-doc".into()), Cap::Tool("grep".into())]
        );
        assert_eq!(ask("tool:find-doc"), Ok(Cap::Tool("find-doc".into())));
        assert_eq!(Cap::Tool("find-doc".into()).ask(), "tool:find-doc");
        assert!(Cap::Tool("find-doc".into()).needs_run());
        for bad in ["tool:", "tool:Find", "tool:a_b", "tool:abcdefghijklmnopq"] {
            assert_eq!(
                ask(bad).unwrap_err(),
                format!("{bad}: a tool's id is 1 to 16 characters of a-z and -")
            );
        }
        assert_eq!(
            grants(&format!("{C} tool:grep tool:grep")).unwrap_err(),
            "tool:grep is granted twice"
        );
        let got = compare(&words(&["tool:grep"]), Some(&g), C);
        assert!(got.granted(), "{got:?}");
        assert_eq!(got.unasked, ["tool:find-doc"]);
    }

    #[test]
    fn a_grant_of_a_later_tehas_is_refused_naming_the_word() {
        for word in [
            "gate:verify",
            "hook:before:work",
            "hook:after:merge",
            "factory-read",
            "factory-sessions",
        ] {
            assert_eq!(
                grants(&format!("{C} view {word}")).unwrap_err(),
                format!("{word} is reserved for plugins v2")
            );
        }
    }

    #[test]
    fn the_merge_is_no_grant_and_an_answer_waits_for_2_1() {
        let merge = "merge is reserved: the merge is a person's, and no plugin is granted it in this release";
        assert_eq!(grants(&format!("{C} view merge")).unwrap_err(), merge);
        assert_eq!(ask("merge").unwrap_err(), merge);
        for word in ["answer:park", "answer:plan"] {
            assert_eq!(
                grants(&format!("{C} {word}")).unwrap_err(),
                format!("{word} is reserved for plugins v2")
            );
        }
        let got = compare(&words(&["merge", "answer:park"]), None, C);
        assert_eq!(
            got.reserved,
            [merge, "answer:park is reserved for plugins v2"]
        );
        assert!(got.unknown.is_empty());
        assert!(!got.granted());
    }

    #[test]
    fn a_phase_word_is_reserved_like_the_answer_family() {
        // The other held grant family of vetted `held` reads alike on the
        // manifest paths, whatever follows the front.
        for word in ["phase:review", "phase:1"] {
            assert_eq!(
                grants(&format!("{C} {word}")).unwrap_err(),
                format!("{word} is reserved for plugins v2")
            );
            assert_eq!(
                ask(word).unwrap_err(),
                format!("{word} is reserved for plugins v2")
            );
        }
        let got = compare(&words(&["phase:review", "phase:1"]), None, C);
        assert_eq!(
            got.reserved,
            [
                "phase:review is reserved for plugins v2",
                "phase:1 is reserved for plugins v2"
            ]
        );
        assert!(got.unknown.is_empty());
        assert!(!got.granted());
    }

    fn words(asks: &[&str]) -> Vec<String> {
        asks.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn every_ask_granted_at_the_pin_runs() {
        let g = grants(&format!(
            "{C} view product model:2000000 action:refresh hook:after:change.offered"
        ))
        .unwrap();
        let asks = words(&[
            "view",
            "product",
            "model",
            "action:refresh",
            "hook:after:change.offered",
        ]);
        let got = compare(&asks, Some(&g), C);
        assert!(got.granted(), "{got:?}");
        assert_eq!(got, Compared::default());
    }

    #[test]
    fn an_ask_not_granted_is_missing_and_a_grant_not_asked_gives_nothing() {
        let g = grants(&format!("{C} view model:10")).unwrap();
        let got = compare(&words(&["view", "product", "action:refresh"]), Some(&g), C);
        assert_eq!(got.missing, ["product", "action:refresh"]);
        assert_eq!(got.unasked, ["model:10"]);
        assert!(!got.granted());
        assert_eq!(
            got.refusals(),
            [
                "product is asked and not granted",
                "action:refresh is asked and not granted"
            ]
        );
        let none = compare(&words(&["view"]), None, C);
        assert_eq!(none.missing, ["view"]);
        assert!(compare(&[], None, C).granted());
    }

    /// The shortest secret that the mask holds has eight letters: a word of seven is said,
    /// and one of eight is not, alone and behind the front of a grant.
    #[test]
    fn a_refused_grant_of_eight_letters_is_named_by_its_place() {
        let why = |word: &str| grants(&format!("{} {word}", "a".repeat(40))).unwrap_err();
        for front in ["", "action:", "view:"] {
            assert!(why(&format!("{front}Abcdefg")).contains("Abcdefg"));
            let long = why(&format!("{front}Abcdefgh"));
            assert!(!long.contains("Abc"), "{long}");
            assert!(long.starts_with("grant 1"), "{long}");
        }
        let twice = why("view action:abcdefgh action:abcdefgh");
        assert_eq!(twice, "grant 3 is granted twice");
    }

    #[test]
    fn grants_for_another_commit_grant_nothing() {
        let g = grants(&format!("{D} view")).unwrap();
        let got = compare(&words(&["view"]), Some(&g), C);
        assert!(got.other_commit);
        assert_eq!(got.missing, ["view"]);
        assert!(got.unasked.is_empty());
        assert_eq!(got.refusals()[0], "the grants are for another commit");
        assert!(!compare(&[], Some(&g), C).granted());
    }

    /// An ask a manifest may write up to 69 characters long shows quoted
    /// and cut when it is reserved or unknown.
    #[test]
    fn a_long_ask_is_shown_cut() {
        let long = "a".repeat(64);
        let got = compare(
            &words(&[&format!("phase:{long}"), &format!("feed:{long}")]),
            None,
            C,
        );
        let mut bad: Vec<String> = got
            .reserved
            .iter()
            .chain(&got.unknown)
            .filter_map(|w| unruly(w))
            .collect();
        if got.reserved.is_empty() || got.unknown.is_empty() {
            bad.push(format!("{got:?}"));
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    #[test]
    fn an_ask_of_a_later_tehas_is_reserved_and_an_unknown_one_said() {
        let got = compare(&words(&["gate:verify", "factory-read", "nope"]), None, C);
        assert_eq!(
            got.reserved,
            [
                "gate:verify is reserved for plugins v2",
                "factory-read is reserved for plugins v2"
            ]
        );
        assert_eq!(got.unknown, ["nope is no capability of plugins v1"]);
        assert!(!got.granted());
    }

    #[test]
    fn the_one_hook_is_named_by_its_event_and_the_1x_word_is_refused() {
        assert_eq!(ask("hook:after:change.offered"), Ok(Cap::HOOK));
        assert_eq!(Cap::HOOK.ask(), "hook:after:change.offered");
        let old = "hook:after:work";
        let why = "hook:after:work: the word is now hook:after:change.offered";
        assert_eq!(ask(old).unwrap_err(), why);
        assert_eq!(grants(&format!("{C} {old}")).unwrap_err(), why);
        let got = compare(&words(&[old, "hook:after:cycle.ended"]), None, C);
        assert_eq!(
            got.reserved,
            [why, "hook:after:cycle.ended is reserved for plugins v2"]
        );
        assert!(!got.granted());
    }

    #[test]
    fn an_ask_names_the_model_without_its_tokens() {
        assert_eq!(ask("model"), Ok(Cap::Model));
        assert_eq!(
            ask("model:10").unwrap_err(),
            "model:10: a manifest asks for model; the tokens are the grant's"
        );
    }

    /// A 2.2 manifest names the budget on the ask, so the reviewer matches
    /// `model:2000000` to a grant's `Cap::Model`; `model:images` keeps its
    /// own meaning, and a budget that is not a number is refused.
    #[test]
    fn a_2_x_ask_names_the_model_with_its_budget() {
        assert_eq!(ask_v2("model:2000000"), Ok(Cap::Model));
        assert_eq!(ask_v2("model:images"), Ok(Cap::ModelImages));
        assert_eq!(ask_v2("model"), Ok(Cap::Model));
        assert!(ask_v2("model:many").is_err());
        assert!(ask_v2("model:").is_err());
    }

    #[test]
    fn the_grants_setting_names_the_plugin_in_upper_case() {
        assert_eq!(
            grants_setting("floorplan2"),
            "TEHAS_PLUGIN_GRANTS_FLOORPLAN2"
        );
    }
}
