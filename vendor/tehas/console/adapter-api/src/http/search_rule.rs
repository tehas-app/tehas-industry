// The search rule: which variables of a GraphQL text are search strings,
// and whether one asks a single repository's issues. The same file is
// console/adapter-api/src/http/search_rule.rs and
// console/github/src/corpus/search_rule.rs, each included by its crate's
// gate; a law of tehas-github holds the two to the same bytes, and
// tehas-app/tehas-factory#4526 makes them one.

/// The variables operation `text` passes as the `query` of a `search`
/// field: its search strings, each once. None for a text the rule
/// refuses: a `search` whose `query` is anything but one variable, a
/// search variable with a default, a `$` with no name right after it, a
/// comment, a bracket that does not close or closes none, or outside a
/// string a character that is neither printable ASCII nor GraphQL's
/// whitespace, such as a byte order mark, which GraphQL skips. Its time
/// grows with the text's length alone, however many searches and search
/// variables it holds: each bracket's close is found in one pass, each
/// search reads its own arguments, not theirs, and a variable is looked up
/// in a set of those found, not in their list.
fn searched(text: &str) -> Option<Vec<String>> {
    #[derive(PartialEq)]
    enum T {
        Word(String),
        Var(String),
        Str,
        Mark(char),
    }
    let chars: Vec<char> = text.chars().collect();
    let word = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    let at = |i: usize, s: &str| {
        s.chars()
            .enumerate()
            .all(|(k, c)| chars.get(i + k) == Some(&c))
    };
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        if c == '"' {
            if at(i, "\"\"\"") {
                i += 3;
                while !at(i, "\"\"\"") {
                    if i >= chars.len() {
                        return None;
                    }
                    i += if at(i, "\\\"\"\"") { 4 } else { 1 };
                }
                i += 3;
            } else {
                i += 1;
                loop {
                    match chars.get(i) {
                        None | Some('\n' | '\r') => return None,
                        Some('\\') => i += 2,
                        Some('"') => break,
                        Some(_) => i += 1,
                    }
                }
                i += 1;
            }
            tokens.push(T::Str);
            continue;
        }
        if c == '#' || !matches!(c, ' '..='~' | '\t' | '\n' | '\r') {
            return None;
        }
        if word(&c) || c == '$' {
            let start = i + usize::from(c == '$');
            i = start;
            while chars.get(i).is_some_and(word) {
                i += 1;
            }
            if i == start {
                return None;
            }
            let w: String = chars[start..i].iter().collect();
            tokens.push(if c == '$' { T::Var(w) } else { T::Word(w) });
            continue;
        }
        if !matches!(c, ' ' | '\t' | '\n' | '\r' | ',') {
            tokens.push(T::Mark(c));
        }
        i += 1;
    }
    // The token that closes each bracket, by the one that opens it.
    let mut close = vec![0; tokens.len()];
    let mut open = Vec::new();
    for (n, t) in tokens.iter().enumerate() {
        match t {
            T::Mark('(' | '[' | '{') => open.push(n),
            T::Mark(')' | ']' | '}') => close[open.pop()?] = n,
            _ => {}
        }
    }
    if !open.is_empty() {
        return None;
    }
    let named = |t: Option<&T>, name: &str| matches!(t, Some(T::Word(w)) if w == name);
    let mut found: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for n in 0..tokens.len() {
        if !named(tokens.get(n), "search") || tokens.get(n + 1) != Some(&T::Mark('(')) {
            continue;
        }
        let mut given = Vec::new();
        let mut k = n + 2;
        while k < close[n + 1] {
            if matches!(tokens[k], T::Mark('(' | '[' | '{')) {
                k = close[k] + 1;
                continue;
            }
            if named(tokens.get(k), "query") && tokens.get(k + 1) == Some(&T::Mark(':')) {
                given.push(tokens.get(k + 2));
            }
            k += 1;
        }
        match given.as_slice() {
            [Some(T::Var(v))] => {
                if seen.insert(v.as_str()) {
                    found.push(v.clone());
                }
            }
            _ => return None,
        }
    }
    // A variable's definition is `$v:`, its type, then `=` for a default.
    for (n, t) in tokens.iter().enumerate() {
        let T::Var(v) = t else { continue };
        if !seen.contains(v.as_str()) || tokens.get(n + 1) != Some(&T::Mark(':')) {
            continue;
        }
        let after = tokens[n + 2..]
            .iter()
            .find(|t| !matches!(t, T::Word(_) | T::Mark('[' | ']' | '!')));
        if after == Some(&T::Mark('=')) {
            return None;
        }
    }
    Some(found)
}

/// Whether path segment `s`, decoded, is `word` in any case, or starts so
/// before a character no name holds: `search;x` is a search's segment.
fn names(s: &str, word: &str) -> bool {
    s.get(..word.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(word))
        && !s[word.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
}

/// The qualifiers a search string may hold beside its one `repo:`: none
/// of them scopes a search to a repository or an account.
const QUALIFIERS: [&str; 9] = [
    "is", "label", "sort", "closed", "created", "updated", "in", "state", "no",
];

/// Whether search string `q` asks the issues of `repo` alone. It splits
/// into terms at the spaces outside quotes. One term is `repo:` and
/// `repo`, in any case, spelt plain: a lowercase key, no `-` before it
/// and no quote. Every other term is a plain word that is no boolean, a
/// quoted phrase, or a qualifier of [`QUALIFIERS`], negated or not: a
/// dated one's value of date and range characters alone, any other's a
/// list split by commas of plain values (`[A-Za-z0-9_.-]`) or quoted
/// phrases. A quote opens only where a term, a qualifier's value or an
/// item of its list starts, and closes only where it ends. Inside quotes
/// it takes printable ASCII but `\`, and beyond ASCII letters and digits
/// alone, none of them a character Unicode says may be drawn as nothing.
/// Outside quotes it takes printable ASCII but `\`, `(`, `)`, `[`, `]`,
/// `{`, `}`, `|`, `'`, `+` and `%`, and `<` and `>` only in a dated
/// value. So a control character, a space but ASCII's, a quote mark that
/// is not ASCII's and any character GitHub may read as a space or not at
/// all are refused.
fn one_repository(q: &str, repo: &str) -> bool {
    let chars: Vec<char> = q.chars().collect();
    let mut terms: Vec<String> = vec![String::new()];
    let mut quoted = false;
    for (i, &c) in chars.iter().enumerate() {
        // Unicode's Default_Ignorable_Code_Point.
        let ignorable = matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fff8}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        );
        let Some(term) = terms.last_mut() else {
            return false;
        };
        if c == '"' {
            let fits = if quoted {
                matches!(chars.get(i + 1), None | Some(' ' | ','))
            } else {
                term.is_empty()
                    || (term.ends_with(':') && term.matches(':').count() == 1)
                    || (term.ends_with(',') && term.contains(':'))
            };
            if !fits {
                return false;
            }
            quoted = !quoted;
        } else if quoted {
            let kept = (matches!(c, ' '..='~') && c != '\\')
                || (!c.is_ascii() && c.is_alphanumeric() && !ignorable);
            if !kept {
                return false;
            }
        } else {
            match c {
                ' ' => {
                    terms.push(String::new());
                    continue;
                }
                '\\' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\'' | '+' | '%' => return false,
                '!'..='~' => {}
                _ => return false,
            }
        }
        term.push(c);
    }
    if quoted {
        return false;
    }
    let phrase = |s: &str| {
        s.len() >= 2 && s.starts_with('"') && s.matches('"').count() == 2 && s.ends_with('"')
    };
    let mut repos = 0;
    for term in terms.iter().filter(|t| !t.is_empty()) {
        if term.starts_with('"') {
            if !phrase(term) {
                return false;
            }
            continue;
        }
        let Some((key, value)) = term.split_once(':') else {
            if term.contains(['<', '>'])
                || ["OR", "AND", "NOT"]
                    .iter()
                    .any(|w| term.eq_ignore_ascii_case(w))
            {
                return false;
            }
            continue;
        };
        if key == "repo" {
            let plain = value.split('/').count() == 2
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'));
            if !plain || !value.eq_ignore_ascii_case(repo) {
                return false;
            }
            repos += 1;
            continue;
        }
        let key = key.strip_prefix('-').unwrap_or(key);
        if !QUALIFIERS.contains(&key) || value.is_empty() {
            return false;
        }
        if matches!(key, "closed" | "created" | "updated") {
            if !value.chars().all(|c| {
                c.is_ascii_digit()
                    || matches!(c, 'T' | 'Z' | ':' | '.' | '<' | '>' | '=' | '*' | '-')
            }) {
                return false;
            }
            continue;
        }
        let mut rest = value;
        loop {
            let item = if let Some(inside) = rest.strip_prefix('"') {
                &rest[..inside.find('"').map_or(rest.len(), |k| k + 2)]
            } else {
                rest.split(',').next().unwrap_or("")
            };
            let fits = if item.starts_with('"') {
                phrase(item)
            } else {
                !item.is_empty()
                    && item
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
            };
            if !fits {
                return false;
            }
            match rest[item.len()..].strip_prefix(',') {
                Some(next) => rest = next,
                None if rest.len() == item.len() => break,
                None => return false,
            }
        }
    }
    repos == 1
}
