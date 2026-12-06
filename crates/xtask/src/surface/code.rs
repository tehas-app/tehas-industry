//! The sources the surface is read from, parsed once with `syn`. Every read
//! names the file and the item it wants, and fails when it is not there, so
//! a rename in the code stops `cargo xtask surface` rather than dropping a
//! name from the list without a word.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use syn::visit::Visit;
use syn::{Attribute, Expr, ImplItem, Item, Lit, Pat};

/// The parsed files, by their path from the repository's root.
pub struct Code {
    root: PathBuf,
    files: BTreeMap<String, syn::File>,
}

/// Whether an item carries `#[cfg(test)]`: test code is not surface.
pub fn is_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("cfg")
            && a.parse_args::<syn::Meta>()
                .is_ok_and(|m| m.path().is_ident("test"))
    })
}

/// A `fn` as the surface reads it: a free function or a method.
pub struct Function<'a> {
    pub sig: &'a syn::Signature,
    pub block: &'a syn::Block,
}

/// The items of a file and of its inline modules, test modules left out.
fn items(file: &syn::File) -> Vec<&Item> {
    fn walk<'a>(items: &'a [Item], out: &mut Vec<&'a Item>) {
        for item in items {
            if let Item::Mod(m) = item {
                if is_test(&m.attrs) {
                    continue;
                }
                if let Some((_, inner)) = &m.content {
                    walk(inner, out);
                }
            }
            out.push(item);
        }
    }
    let mut out = Vec::new();
    walk(&file.items, &mut out);
    out
}

impl Code {
    /// Parses `files`, each a path from `root`.
    pub fn load(root: &Path, files: &[&str]) -> Result<Code, String> {
        let mut parsed = BTreeMap::new();
        for rel in files {
            if parsed.contains_key(*rel) {
                continue;
            }
            let path = root.join(rel);
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let file = syn::parse_file(&text).map_err(|e| format!("{rel}: {e}"))?;
            parsed.insert((*rel).to_owned(), file);
        }
        Ok(Code {
            root: root.to_owned(),
            files: parsed,
        })
    }

    pub fn file(&self, rel: &str) -> Result<&syn::File, String> {
        self.files
            .get(rel)
            .ok_or_else(|| format!("{rel} was not loaded"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The expression of the `const` (or `static`) `name` in `rel`. A name
    /// written `module::NAME` is looked for in that inline module only.
    fn const_expr(&self, rel: &str, name: &str) -> Result<&Expr, String> {
        let scope: Vec<&Item> = match name.rsplit_once("::") {
            Some((module, _)) => {
                let mut list: &[Item] = &self.file(rel)?.items;
                for m in module.split("::") {
                    list = list
                        .iter()
                        .find_map(|i| match i {
                            Item::Mod(x) if x.ident == m => x.content.as_ref().map(|c| &c.1[..]),
                            _ => None,
                        })
                        .ok_or_else(|| format!("{rel}: no module {m}"))?;
                }
                list.iter().collect()
            }
            None => items(self.file(rel)?),
        };
        let name = name.rsplit("::").next().unwrap_or(name);
        let found: Vec<&Expr> = scope
            .into_iter()
            .filter_map(|item| match item {
                Item::Const(c) if c.ident == name => Some(&*c.expr),
                Item::Static(s) if s.ident == name => Some(&*s.expr),
                _ => None,
            })
            .collect();
        match found.as_slice() {
            [one] => Ok(one),
            [] => Err(format!("{rel}: no const {name}")),
            _ => Err(format!("{rel}: more than one const {name}")),
        }
    }

    /// The text of the string `const` `name` in `rel`: a literal, another
    /// const of the same file, or an `include_str!` of a file beside it.
    pub fn str_const(&self, rel: &str, name: &str) -> Result<String, String> {
        let expr = self.const_expr(rel, name)?;
        self.str_of(rel, expr)
            .ok_or_else(|| format!("{rel}: const {name} is not a string this can read"))
    }

    fn str_of(&self, rel: &str, expr: &Expr) -> Option<String> {
        match expr {
            Expr::Lit(l) => match &l.lit {
                Lit::Str(s) => Some(s.value()),
                _ => None,
            },
            // Only a const of this file: `settings::X` names another crate's,
            // and `const X = settings::X` would otherwise read itself.
            Expr::Path(p) if p.path.segments.len() == 1 => {
                let name = p.path.segments.last()?.ident.to_string();
                self.str_const(rel, &name).ok()
            }
            // `settings::view::annex::NAME` names the annex module's const
            // (#2259): the module is the one owner of the annex names, so
            // every crate reads its name there and the surface follows.
            // A qualified path reaching into `settings` is read from that
            // file: the last segment is the const, the ones before it name
            // the file under the settings crate, a module per segment.
            // The guard is written without `?`: `segments` is never empty,
            // and a `?` here would leave no way to say what went wrong.
            Expr::Path(p)
                if p.path.segments.len() > 1
                    && p.path.segments.iter().next()?.ident == "settings" =>
            {
                // The first segment names the crate, not a file: the
                // path under the settings crate is the segments between
                // it and the const, a module per segment.
                let mut segs = p.path.segments.iter().skip(1).map(|s| s.ident.to_string());
                let name = segs.next_back()?;
                let mut rel = String::from("crates/settings/src");
                for s in segs {
                    rel.push('/');
                    rel.push_str(&s);
                }
                rel.push_str(".rs");
                self.str_const(&rel, &name).ok()
            }
            Expr::Macro(m) if m.mac.path.is_ident("include_str") => {
                let file: syn::LitStr = m.mac.parse_body().ok()?;
                let dir = self.root.join(rel);
                std::fs::read_to_string(dir.parent()?.join(file.value())).ok()
            }
            _ => None,
        }
    }

    /// The strings of the array `const` `name` in `rel`, each a literal or
    /// another const of the same file.
    pub fn str_list(&self, rel: &str, name: &str) -> Result<Vec<String>, String> {
        let Expr::Array(a) = self.const_expr(rel, name)? else {
            return Err(format!("{rel}: const {name} is not an array"));
        };
        a.elems
            .iter()
            .map(|e| {
                self.str_of(rel, e)
                    .ok_or_else(|| format!("{rel}: an element of {name} is not a string"))
            })
            .collect()
    }

    /// The integer `const` `name` in `rel`.
    pub fn int_const(&self, rel: &str, name: &str) -> Result<u64, String> {
        match self.const_expr(rel, name)? {
            Expr::Lit(syn::ExprLit {
                lit: Lit::Int(i), ..
            }) => i.base10_parse().map_err(|e| format!("{rel}: {name}: {e}")),
            _ => Err(format!("{rel}: const {name} is not an integer")),
        }
    }

    /// Every string const of `rel`, by name.
    pub fn str_consts(&self, rel: &str) -> Result<BTreeMap<String, String>, String> {
        let mut out = BTreeMap::new();
        for item in items(self.file(rel)?) {
            if let Item::Const(c) = item
                && let Some(v) = self.str_of(rel, &c.expr)
            {
                out.insert(c.ident.to_string(), v);
            }
        }
        Ok(out)
    }

    /// The one `fn` named `name` in `rel`, free or in an `impl`.
    pub fn function(&self, rel: &str, name: &str) -> Result<Function<'_>, String> {
        let mut found = Vec::new();
        for item in items(self.file(rel)?) {
            match item {
                Item::Fn(f) if f.sig.ident == name && !is_test(&f.attrs) => found.push(Function {
                    sig: &f.sig,
                    block: &f.block,
                }),
                Item::Impl(i) if !is_test(&i.attrs) => {
                    for ii in &i.items {
                        if let ImplItem::Fn(f) = ii
                            && f.sig.ident == name
                        {
                            found.push(Function {
                                sig: &f.sig,
                                block: &f.block,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(format!("{rel}: no fn {name}")),
            _ => Err(format!("{rel}: more than one fn {name}")),
        }
    }

    /// The struct `name` in `rel`.
    pub fn structure(&self, rel: &str, name: &str) -> Option<&syn::ItemStruct> {
        items(self.file(rel).ok()?)
            .into_iter()
            .find_map(|item| match item {
                Item::Struct(s) if s.ident == name => Some(s),
                _ => None,
            })
    }

    /// The enum `name` in `rel`.
    pub fn enumeration(&self, rel: &str, name: &str) -> Result<&syn::ItemEnum, String> {
        items(self.file(rel)?)
            .into_iter()
            .find_map(|item| match item {
                Item::Enum(e) if e.ident == name => Some(e),
                _ => None,
            })
            .ok_or_else(|| format!("{rel}: no enum {name}"))
    }

    /// The items of `rel` outside its test modules.
    pub fn items(&self, rel: &str) -> Result<Vec<&Item>, String> {
        Ok(items(self.file(rel)?))
    }
}

/// Every string literal under `node`, macros' bodies included where they
/// parse as expressions (`format!`, `println!` and the like).
pub fn literals<'a, N: VisitNode<'a> + ?Sized>(node: &'a N) -> Vec<String> {
    #[derive(Default)]
    struct V(Vec<String>);
    impl<'a> Visit<'a> for V {
        fn visit_lit_str(&mut self, s: &'a syn::LitStr) {
            self.0.push(s.value());
        }
        // Doc comments are attributes holding a string: prose, not code.
        fn visit_attribute(&mut self, _: &'a Attribute) {}
        fn visit_macro(&mut self, m: &'a syn::Macro) {
            for tree in m.tokens.clone() {
                collect_token_literals(tree, &mut self.0);
            }
        }
        fn visit_item_mod(&mut self, m: &'a syn::ItemMod) {
            if !is_test(&m.attrs) {
                syn::visit::visit_item_mod(self, m);
            }
        }
    }
    let mut v = V::default();
    node.visit_with(&mut v);
    v.0
}

/// The string literals in a macro's tokens, nested groups too.
fn collect_token_literals(tree: proc_macro2::TokenTree, out: &mut Vec<String>) {
    match tree {
        proc_macro2::TokenTree::Literal(l) => {
            if let Ok(Lit::Str(s)) = syn::parse_str::<Lit>(&l.to_string()) {
                out.push(s.value());
            }
        }
        proc_macro2::TokenTree::Group(g) => {
            for t in g.stream() {
                collect_token_literals(t, out);
            }
        }
        _ => {}
    }
}

/// A node `literals` and the other walks can visit.
pub trait VisitNode<'a> {
    fn visit_with<V: Visit<'a>>(&'a self, v: &mut V);
}

impl<'a> VisitNode<'a> for syn::Block {
    fn visit_with<V: Visit<'a>>(&'a self, v: &mut V) {
        v.visit_block(self);
    }
}

impl<'a> VisitNode<'a> for syn::File {
    fn visit_with<V: Visit<'a>>(&'a self, v: &mut V) {
        v.visit_file(self);
    }
}

/// The string literals of the patterns of the match arms under `node`, and
/// those an `==` or `!=` compares something with.
pub fn matched_literals<'a, N: VisitNode<'a> + ?Sized>(node: &'a N) -> BTreeSet<String> {
    #[derive(Default)]
    struct V(BTreeSet<String>);
    impl<'a> Visit<'a> for V {
        fn visit_arm(&mut self, arm: &'a syn::Arm) {
            pat_literals(&arm.pat, &mut self.0);
            syn::visit::visit_arm(self, arm);
        }
        fn visit_expr_binary(&mut self, b: &'a syn::ExprBinary) {
            if matches!(b.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_)) {
                for side in [&*b.left, &*b.right] {
                    if let Expr::Lit(syn::ExprLit {
                        lit: Lit::Str(s), ..
                    }) = side
                    {
                        self.0.insert(s.value());
                    }
                }
            }
            syn::visit::visit_expr_binary(self, b);
        }
    }
    let mut v = V::default();
    node.visit_with(&mut v);
    v.0
}

fn pat_literals(pat: &Pat, out: &mut BTreeSet<String>) {
    match pat {
        Pat::Lit(syn::ExprLit {
            lit: Lit::Str(s), ..
        }) => {
            out.insert(s.value());
        }
        Pat::Or(o) => o.cases.iter().for_each(|c| pat_literals(c, out)),
        _ => {}
    }
}

/// What a `#[serde(...)]` attribute sets for `key`: `rename = "x"` gives
/// `Some("x")`.
pub fn serde_value(attrs: &[Attribute], key: &str) -> Option<String> {
    let mut out = None;
    for a in attrs.iter().filter(|a| a.path().is_ident("serde")) {
        let _ = a.parse_nested_meta(|m| {
            if m.path.is_ident(key) {
                let s: syn::LitStr = m.value()?.parse()?;
                out = Some(s.value());
            } else if m.input.peek(syn::Token![=]) {
                let _: Expr = m.value()?.parse()?;
            }
            Ok(())
        });
    }
    out
}

/// Whether a `#[serde(...)]` attribute names the word `flag`, as
/// `deny_unknown_fields` or `transparent`.
pub fn serde_flag(attrs: &[Attribute], flag: &str) -> bool {
    let mut out = false;
    for a in attrs.iter().filter(|a| a.path().is_ident("serde")) {
        let _ = a.parse_nested_meta(|m| {
            if m.path.is_ident(flag) {
                out = true;
            } else if m.input.peek(syn::Token![=]) {
                let _: Expr = m.value()?.parse()?;
            }
            Ok(())
        });
    }
    out
}

impl Code {
    /// The format strings of the `format!` calls in `func` of `rel`, in order.
    pub fn formats(&self, rel: &str, func: &str) -> Result<Vec<String>, String> {
        #[derive(Default)]
        struct V(Vec<String>);
        impl<'a> Visit<'a> for V {
            fn visit_macro(&mut self, m: &'a syn::Macro) {
                if m.path.is_ident("format")
                    && let Ok(args) = m.parse_body_with(
                        syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated,
                    )
                    && let Some(Expr::Lit(syn::ExprLit {
                        lit: Lit::Str(s), ..
                    })) = args.first()
                {
                    self.0.push(s.value());
                }
            }
        }
        let f = self.function(rel, func)?;
        let mut v = V::default();
        f.block.visit_with(&mut v);
        if v.0.is_empty() {
            return Err(format!("{rel}: {func} has no format!"));
        }
        Ok(v.0)
    }
}

/// `template` with each `{name}` filled: by the string const of that name
/// in `consts`, else by `names`. `{}` takes `names`' entry for `""`. A name
/// neither gives stops the read.
pub fn fill(
    template: &str,
    consts: &BTreeMap<String, String>,
    names: &[(&str, &str)],
) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if tail.starts_with("{{") || tail.starts_with("}}") {
            out.push_str(&tail[..1]);
            rest = &tail[2..];
            continue;
        }
        let end = tail
            .find('}')
            .ok_or_else(|| format!("{template:?}: an open {{"))?;
        let inner = &tail[1..end];
        let name = inner.split(':').next().unwrap_or("");
        let value = consts
            .get(name)
            .map(String::as_str)
            .or_else(|| names.iter().find(|(n, _)| *n == name).map(|(_, v)| *v))
            .ok_or_else(|| format!("{template:?}: nothing fills {{{name}}}"))?;
        out.push_str(value);
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}
