//! What GitHub's GraphQL refuses before it answers: a question that does
//! not fit its schema. GitHub refuses such a question whole, so one wrong
//! fragment loses every field beside it (#2879). The fake refuses as GitHub
//! does, and `ports/tests/questions.rs` holds every question to it.
//!
//! The schema is `schema.graphql`, a cut of the one GitHub publishes: the
//! types and fields the adapter's questions name, as GitHub has them. A
//! field outside the cut is refused as one GitHub does not have, so a new
//! question may need the cut made again; `questions.rs` makes it.
//!
//! It reads what the adapter writes and no more: one operation, inline
//! fragments with a type, no directive. Anything else is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

static SCHEMA: LazyLock<Schema> =
    LazyLock::new(|| Schema::read(include_str!("schema.graphql")).expect("the cut schema"));

/// Why GitHub would refuse `question`, or None when it fits the schema.
pub(crate) fn refusal(question: &str) -> Option<String> {
    SCHEMA.check(question).err()
}

/// `refusal` of the question a request's `body` asks.
#[cfg(test)]
pub(crate) fn refusal_of(body: &str) -> Option<String> {
    let body: serde_json::Value = serde_json::from_str(body).expect("a question's body is JSON");
    refusal(body["query"].as_str().expect("a question has a text"))
}

type Checked<T> = Result<T, String>;

/// The types every GraphQL schema has and none defines.
const BUILT_IN: [&str; 5] = ["Boolean", "Float", "ID", "Int", "String"];

/// The names a question uses, each field under its type; a type used with
/// no field of its own, as an enum, has none.
pub(crate) type Used = BTreeMap<String, BTreeSet<String>>;

/// The name of a type without its lists and its marks of never null.
fn named(ty: &str) -> &str {
    ty.trim_matches(['[', ']', '!'])
}

/// What a list type holds.
fn held(ty: &str) -> Option<&str> {
    ty.strip_prefix('[')?.strip_suffix(']')
}

/// Whether a variable of type `var` may stand where `place` is asked.
fn fits(var: &str, place: &str) -> bool {
    if let Some(place) = place.strip_suffix('!') {
        return var.strip_suffix('!').is_some_and(|var| fits(var, place));
    }
    let var = var.strip_suffix('!').unwrap_or(var);
    match (held(var), held(place)) {
        (Some(var), Some(place)) => fits(var, place),
        (None, None) => var == place,
        _ => false,
    }
}

/// A field of a type, an argument, or a field of an input.
struct Field {
    ty: String,
    args: BTreeMap<String, Field>,
    default: Option<String>,
}

impl Field {
    /// Whether a question that names it not is refused.
    fn required(&self) -> bool {
        self.ty.ends_with('!') && self.default.is_none()
    }
}

#[derive(Default)]
struct Type {
    /// The word the schema defines it with: `type`, `enum` and so on.
    word: String,
    /// What it implements, a union's types or an enum's values.
    names: BTreeSet<String>,
    fields: BTreeMap<String, Field>,
}

pub(crate) struct Schema(BTreeMap<String, Type>);

/// The words of a GraphQL text: names, numbers, texts in quotes and signs.
fn words(text: &str) -> Checked<Vec<&str>> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        let Some(first) = rest.chars().next() else {
            return Ok(out);
        };
        let word = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
        let len = if first == '#' {
            rest = rest.split_once('\n').map_or("", |(_, after)| after);
            continue;
        } else if rest.starts_with("...") {
            3
        } else if let Some(after) = rest.strip_prefix("\"\"\"") {
            after.find("\"\"\"").ok_or("a text with no end")? + 6
        } else if let Some(after) = rest.strip_prefix('"') {
            after.find('"').ok_or("a text with no end")? + 2
        } else if word(first) {
            rest.find(|c| !word(c)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (one, after) = rest.split_at(len);
        out.push(one);
        rest = after;
    }
}

/// The words of a text, read from the front.
struct Reader<'a> {
    words: Vec<&'a str>,
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Checked<Reader<'a>> {
        Ok(Reader {
            words: words(text)?,
            at: 0,
        })
    }

    fn peek(&self) -> &'a str {
        self.words.get(self.at).copied().unwrap_or("")
    }

    fn next(&mut self) -> &'a str {
        let word = self.peek();
        self.at += 1;
        word
    }

    fn eat(&mut self, word: &str) -> bool {
        let there = self.peek() == word;
        self.at += usize::from(there);
        there
    }

    fn expect(&mut self, word: &str) -> Checked<()> {
        let found = self.next();
        if found == word {
            Ok(())
        } else {
            Err(format!("Expected \"{word}\", found \"{found}\""))
        }
    }

    fn name(&mut self) -> Checked<&'a str> {
        let word = self.next();
        if word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            Ok(word)
        } else {
            Err(format!("Expected a name, found \"{word}\""))
        }
    }

    /// A type as it is written, with no space.
    fn ty(&mut self) -> Checked<String> {
        let mut ty = if self.eat("[") {
            let held = self.ty()?;
            self.expect("]")?;
            format!("[{held}]")
        } else {
            self.name()?.to_owned()
        };
        if self.eat("!") {
            ty.push('!');
        }
        Ok(ty)
    }

    /// Passes a directive or a text the schema says about what follows.
    fn pass_notes(&mut self) {
        while self.peek().starts_with('"') || self.peek() == "@" {
            if self.next() == "@" {
                self.next();
                if self.peek() == "(" {
                    while !["", ")"].contains(&self.next()) {}
                }
            }
        }
    }

    /// The fields of a type of the schema, or the arguments of a field, to
    /// the sign `end`.
    fn fields(&mut self, end: &str) -> Checked<BTreeMap<String, Field>> {
        let mut out = BTreeMap::new();
        loop {
            self.pass_notes();
            if self.eat(end) {
                return Ok(out);
            }
            let name = self.name()?.to_owned();
            let args = if self.eat("(") {
                self.fields(")")?
            } else {
                BTreeMap::new()
            };
            self.expect(":")?;
            let ty = self.ty()?;
            let default = if self.eat("=") {
                let from = self.at;
                if ["{", "["].contains(&self.next()) {
                    while !["", "}", "]"].contains(&self.next()) {}
                }
                Some(self.words[from..self.at].join(" "))
            } else {
                None
            };
            out.insert(name, Field { ty, args, default });
        }
    }
}

impl Schema {
    pub(crate) fn read(text: &str) -> Checked<Schema> {
        let mut r = Reader::new(text)?;
        let mut types: BTreeMap<String, Type> = BUILT_IN
            .map(|name| {
                let word = "scalar".to_owned();
                (
                    name.to_owned(),
                    Type {
                        word,
                        ..Type::default()
                    },
                )
            })
            .into();
        loop {
            r.pass_notes();
            let mut ty = Type {
                word: r.next().to_owned(),
                ..Type::default()
            };
            match ty.word.as_str() {
                "" => return Ok(Schema(types)),
                "directive" => {
                    r.pass_notes();
                    r.expect("on")?;
                    r.name()?;
                    while r.eat("|") {
                        r.name()?;
                    }
                    continue;
                }
                "scalar" | "enum" | "input" | "union" | "type" | "interface" => {}
                other => return Err(format!("the schema has a \"{other}\"")),
            }
            let name = r.name()?.to_owned();
            let between = if r.eat("implements") {
                "&"
            } else if ty.word == "union" {
                r.pass_notes();
                r.expect("=")?;
                "|"
            } else {
                ""
            };
            if !between.is_empty() {
                r.eat(between);
                ty.names.insert(r.name()?.to_owned());
                while r.eat(between) {
                    ty.names.insert(r.name()?.to_owned());
                }
            }
            r.pass_notes();
            if ty.word == "enum" {
                r.expect("{")?;
                r.pass_notes();
                while !r.eat("}") {
                    ty.names.insert(r.name()?.to_owned());
                    r.pass_notes();
                }
            } else if r.eat("{") {
                ty.fields = r.fields("}")?;
            }
            types.insert(name, ty);
        }
    }

    /// The names `question` uses, or why GitHub would refuse it.
    pub(crate) fn check(&self, question: &str) -> Checked<Used> {
        let mut check = Check {
            schema: self,
            r: Reader::new(question)?,
            vars: BTreeMap::new(),
            unused: BTreeSet::new(),
            used: Used::new(),
        };
        check.operation()?;
        Ok(check.used)
    }

    fn get(&self, name: &str) -> Checked<&Type> {
        self.0
            .get(name)
            .ok_or_else(|| format!("No such type {name}"))
    }

    /// The types of object a value of `name` can be.
    fn objects<'a>(&'a self, name: &'a str) -> BTreeSet<&'a str> {
        match self.0.get(name) {
            Some(t) if t.word == "union" => t.names.iter().map(String::as_str).collect(),
            Some(t) if t.word == "interface" => self
                .0
                .iter()
                .filter(|(_, t)| t.word == "type" && t.names.contains(name))
                .map(|(n, _)| n.as_str())
                .collect(),
            _ => BTreeSet::from([name]),
        }
    }

    /// The schema cut to what `used` names, as a text `read` takes: each
    /// field with all its arguments, each enum with all its values.
    #[cfg(test)]
    pub(crate) fn cut(&self, used: &Used) -> String {
        let list = |fields: &BTreeMap<String, Field>| {
            let each = fields.iter().map(|(name, f)| {
                let default = f.default.as_ref().map(|d| format!(" = {d}"));
                format!("{name}: {}{}", f.ty, default.unwrap_or_default())
            });
            each.collect::<Vec<_>>().join(", ")
        };
        let mut out =
            "# Cut from GitHub's published schema by ports/tests/questions.rs.\n".to_owned();
        for (name, fields) in used.iter().filter(|(n, _)| !BUILT_IN.contains(&n.as_str())) {
            let t = &self.0[name];
            let names = t.names.iter().map(String::as_str).collect::<Vec<_>>();
            out.push_str(&format!("{} {name}", t.word));
            match t.word.as_str() {
                "union" => out.push_str(&format!(" = {}", names.join(" | "))),
                "enum" => out.push_str(&format!(" {{ {} }}", names.join(" "))),
                "input" => out.push_str(&format!(" {{ {} }}", list(&t.fields))),
                _ => {
                    if !names.is_empty() {
                        out.push_str(&format!(" implements {}", names.join(" & ")));
                    }
                    if !fields.is_empty() {
                        out.push_str(" {\n");
                        for field in fields {
                            let f = &t.fields[field];
                            let args = match f.args.is_empty() {
                                true => String::new(),
                                false => format!("({})", list(&f.args)),
                            };
                            out.push_str(&format!("  {field}{args}: {}\n", f.ty));
                        }
                        out.push('}');
                    }
                }
            }
            out.push('\n');
        }
        out
    }
}

/// One question as it is read against the schema.
struct Check<'a> {
    schema: &'a Schema,
    r: Reader<'a>,
    /// The variables' types.
    vars: BTreeMap<&'a str, String>,
    unused: BTreeSet<&'a str>,
    used: Used,
}

impl<'a> Check<'a> {
    fn operation(&mut self) -> Checked<()> {
        let root = match self.r.next() {
            "query" => "Query",
            "mutation" => "Mutation",
            other => return Err(format!("Expected an operation, found \"{other}\"")),
        };
        if self.r.eat("(") {
            while !self.r.eat(")") {
                self.r.expect("$")?;
                let name = self.r.name()?;
                self.r.expect(":")?;
                let ty = self.r.ty()?;
                self.uses(named(&ty), None)?;
                self.vars.insert(name, ty);
                self.unused.insert(name);
            }
        }
        self.selection(root)?;
        if let Some(name) = self.unused.first() {
            return Err(format!("Variable ${name} is declared but not used"));
        }
        match self.r.next() {
            "" => Ok(()),
            more => Err(format!("Expected the end, found \"{more}\"")),
        }
    }

    /// Takes `ty`, and its field `field`, as used.
    fn uses(&mut self, ty: &str, field: Option<&str>) -> Checked<()> {
        self.schema.get(ty)?;
        let fields = self.used.entry(ty.to_owned()).or_default();
        fields.extend(field.map(str::to_owned));
        Ok(())
    }

    /// The fields asked of a value of type `on`, in their braces.
    fn selection(&mut self, on: &str) -> Checked<()> {
        self.uses(on, None)?;
        self.r.expect("{")?;
        loop {
            if self.r.eat("...") {
                self.r.expect("on")?;
                let to = self.r.name()?;
                self.uses(to, None)?;
                if self
                    .schema
                    .objects(on)
                    .is_disjoint(&self.schema.objects(to))
                {
                    return Err(format!("Fragment on {to} can't be spread inside {on}"));
                }
                self.selection(to)?;
            } else {
                self.field(on)?;
            }
            if self.r.eat("}") {
                return Ok(());
            }
        }
    }

    fn field(&mut self, on: &str) -> Checked<()> {
        let mut name = self.r.name()?;
        if self.r.eat(":") {
            name = self.r.name()?;
        }
        if name == "__typename" {
            return Ok(());
        }
        let schema = self.schema;
        let field = (schema.get(on)?.fields.get(name))
            .ok_or_else(|| format!("Field '{name}' doesn't exist on type '{on}'"))?;
        self.uses(on, Some(name))?;
        if self.r.eat("(") {
            self.arguments(&field.args, ")", name)?;
        } else {
            self.given(&field.args, &BTreeSet::new(), name)?;
        }
        let ty = named(&field.ty);
        let holds = ["type", "interface", "union"].contains(&match schema.0.get(ty) {
            Some(t) => t.word.as_str(),
            None => "",
        });
        match (holds, self.r.peek() == "{") {
            (true, true) => self.selection(ty),
            (false, false) => self.uses(ty, None),
            (true, false) => Err(format!("Field '{name}' of type {ty} must have selections")),
            (false, true) => Err(format!("Field '{name}' of type {ty} has no selections")),
        }
    }

    /// The arguments of `of`, or the fields of an input, to the sign `end`.
    fn arguments(
        &mut self,
        takes: &'a BTreeMap<String, Field>,
        end: &str,
        of: &str,
    ) -> Checked<()> {
        let mut given = BTreeSet::new();
        while !self.r.eat(end) {
            let name = self.r.name()?;
            let field = takes
                .get(name)
                .ok_or_else(|| format!("'{of}' doesn't accept argument '{name}'"))?;
            self.r.expect(":")?;
            self.value(&field.ty, field.default.is_some(), name)?;
            given.insert(name);
        }
        self.given(takes, &given, of)
    }

    /// Whether `of` was given every argument it must have.
    fn given(
        &self,
        takes: &BTreeMap<String, Field>,
        given: &BTreeSet<&str>,
        of: &str,
    ) -> Checked<()> {
        match takes
            .iter()
            .find(|(name, f)| f.required() && !given.contains(name.as_str()))
        {
            Some((name, _)) => Err(format!("'{of}' is missing required argument '{name}'")),
            None => Ok(()),
        }
    }

    /// A value given to the argument `of`, which takes a `ty`.
    fn value(&mut self, ty: &'a str, default: bool, of: &str) -> Checked<()> {
        if self.r.eat("$") {
            let name = self.r.name()?;
            let var = (self.vars.get(name))
                .ok_or_else(|| format!("Variable ${name} is used but not declared"))?;
            self.unused.remove(name);
            let place = if default {
                ty.trim_end_matches('!')
            } else {
                ty
            };
            return match fits(var, place) {
                true => Ok(()),
                false => Err(format!(
                    "Type mismatch on variable ${name} and argument {of}"
                )),
            };
        }
        let ty = ty.strip_suffix('!').unwrap_or(ty);
        if self.r.eat("[") {
            let each = held(ty).ok_or_else(|| format!("Argument '{of}' takes no list"))?;
            while !self.r.eat("]") {
                self.value(each, false, of)?;
            }
            return Ok(());
        }
        let ty = named(ty);
        self.uses(ty, None)?;
        let takes = self.schema.get(ty)?;
        let word = self.r.next();
        let right = match takes.word.as_str() {
            "input" if word == "{" => return self.arguments(&takes.fields, "}", ty),
            "enum" => takes.names.contains(word),
            "scalar" => match ty {
                "Int" => word.parse::<i32>().is_ok(),
                "Boolean" => ["true", "false"].contains(&word),
                _ => word.starts_with('"'),
            },
            _ => false,
        };
        if right {
            Ok(())
        } else {
            Err(format!(
                "Argument '{of}' has an invalid value {word}, not a {ty}"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::refusal;

    /// GitHub's refusals, each in the words it answers or near them: the
    /// fragment that lost the workshop every ticket first.
    #[test]
    fn a_question_github_refuses_is_refused() {
        let of = |fields: &str| {
            let question = format!(
                "query($owner: String!, $name: String!, $number: Int!) {{ repository(owner: $owner, name: $name) {{ issueOrPullRequest(number: $number) {{ ... on Issue {{ {fields} }} }} }} }}"
            );
            refusal(&question).unwrap_or_default()
        };
        let account = "login ... on User { databaseId } ... on Bot { databaseId }";
        for (fields, why) in [
            (
                format!("assignees(first: 1) {{ nodes {{ {account} }} }}"),
                "Fragment on Bot can't be spread inside User",
            ),
            (
                "author { databaseId }".to_owned(),
                "Field 'databaseId' doesn't exist on type 'Actor'",
            ),
            (
                "labels(number: 1) { totalCount }".to_owned(),
                "'labels' doesn't accept argument 'number'",
            ),
            (
                "labels(first: $cursor) { totalCount }".to_owned(),
                "Variable $cursor is used but not declared",
            ),
            (
                "labels(first: $name) { totalCount }".to_owned(),
                "Type mismatch on variable $name and argument first",
            ),
            (
                "timelineItems(first: 1, itemTypes: [CLOSED]) { nodes { __typename } }".to_owned(),
                "Argument 'itemTypes' has an invalid value CLOSED, not a IssueTimelineItemsItemType",
            ),
            (
                "author".to_owned(),
                "Field 'author' of type Actor must have selections",
            ),
            (
                "title { name }".to_owned(),
                "Field 'title' of type String has no selections",
            ),
        ] {
            assert_eq!(of(&fields), why, "{fields}");
        }
        assert_eq!(
            refusal("query($name: String!) { repository(name: $name) { name } }").as_deref(),
            Some("'repository' is missing required argument 'owner'")
        );
        assert_eq!(
            refusal("query($a: Int) { viewer { databaseId } }").as_deref(),
            Some("Variable $a is declared but not used")
        );
    }
}
