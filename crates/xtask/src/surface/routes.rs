//! The routes a server's handler answers, read from its match arms and its
//! conditions. Three shapes are read, as the servers write them:
//!
//! - a tuple of a method and a path: `(&Method::GET, "/annex/obeya/who")`, or with
//!   the path's segments, `(&Method::POST, ["ticket", n, "act"])`, in a
//!   match arm or an `if let`;
//! - a slice of segments with a guard naming the method, `["f", project] if
//!   get`;
//! - a chain of conditions, `method == Method::POST && path == "/annex/obeya/take"`;
//! - a router's registration, `.route("/host/ticket/{n}", any(h_host_link))`:
//!   the path is its literal or the `const` of the same file naming it, and
//!   the method is the `get` or `post` or `any` wrapper, through any chain of
//!   `.fallback(handler)` or `.head(handler)` on it; a matchit `{name}` is
//!   the placeholder a binding gets. A `.route` it cannot read, and any `.nest` or
//!   `.route_service`, stops the read with the file and line.
//!
//! A literal path that starts with `/` is whole; segments and other literals
//! go after the handler's prefix. A binding in a segment is a placeholder
//! (`n` is `<n>`), and `_` as the method is any.

use std::collections::{BTreeMap, BTreeSet};

use syn::visit::Visit;
use syn::{BinOp, Expr, Lit, Pat};

use super::code::{Code, VisitNode};

/// The placeholder a binding in a path stands for, where its name is short.
const BINDINGS: [(&str, &str); 3] = [("f", "factory"), ("name", "factory"), ("p", "path")];

/// Each `METHOD /path` that `func` in `rel` answers, under `prefix`.
pub fn routes(
    code: &Code,
    rel: &str,
    func: &str,
    prefix: &str,
) -> Result<BTreeSet<String>, String> {
    let f = code.function(rel, func)?;
    let consts = code.str_consts(rel)?;
    let mut v = Routes {
        rel,
        func,
        prefix,
        consts,
        out: BTreeSet::new(),
        unreadable: Vec::new(),
    };
    f.block.visit_with(&mut v);
    if let Some(bad) = v.unreadable.first() {
        return Err(bad.clone());
    }
    if v.out.is_empty() {
        return Err(format!("{rel}: {func} answers no route this can read"));
    }
    Ok(v.out)
}

/// Each path that `func` in `rel` hands on to a method of its own for the site
/// `site`: the arms `(Site::<site>, [segments]) => self.<method>(..)`, under
/// `prefix`. Such an arm names no method of HTTP.
pub(super) fn handed_on(
    code: &Code,
    rel: &str,
    func: &str,
    site: &str,
    prefix: &str,
) -> Result<BTreeSet<String>, String> {
    struct V<'s> {
        site: &'s str,
        paths: Vec<String>,
    }
    impl<'a> Visit<'a> for V<'_> {
        fn visit_arm(&mut self, arm: &'a syn::Arm) {
            if let Pat::Tuple(t) = &arm.pat
                && t.elems.len() == 2
                && let Pat::Path(p) = &t.elems[0]
                && p.path
                    .segments
                    .iter()
                    .rev()
                    .nth(1)
                    .is_some_and(|s| s.ident == "Site")
                && p.path.segments.last().is_some_and(|s| s.ident == self.site)
                && calls_self(&arm.body)
            {
                self.paths.extend(paths_of(&t.elems[1]));
            }
            syn::visit::visit_arm(self, arm);
        }
    }
    let mut v = V {
        site,
        paths: Vec::new(),
    };
    code.function(rel, func)?.block.visit_with(&mut v);
    if v.paths.is_empty() {
        return Err(format!("{rel}: {func} hands on no path of Site::{site}"));
    }
    Ok(v.paths.iter().map(|p| format!("{prefix}{p}")).collect())
}

/// Whether `body` is `self.<method>(..)`, awaited or not.
fn calls_self(body: &Expr) -> bool {
    match body {
        Expr::Await(a) => calls_self(&a.base),
        Expr::MethodCall(m) => matches!(&*m.receiver, Expr::Path(p) if p.path.is_ident("self")),
        _ => false,
    }
}

struct Routes<'p> {
    rel: &'p str,
    func: &'p str,
    prefix: &'p str,
    consts: BTreeMap<String, String>,
    out: BTreeSet<String>,
    /// Registrations this reader cannot read, each naming file and line.
    unreadable: Vec<String>,
}

impl Routes<'_> {
    fn add(&mut self, method: &str, paths: Vec<String>) {
        for p in paths {
            let whole = if p.starts_with('/') {
                p
            } else {
                format!("{}{p}", self.prefix)
            };
            self.out.insert(format!("{method} {whole}"));
        }
    }

    /// The registration `route(path, wrapper(handler))` adds, or why it
    /// cannot read it.
    fn read_route(&mut self, e: &syn::ExprMethodCall) -> Option<String> {
        if e.args.len() != 2 {
            return Some("its arguments are not the path and the handler".to_owned());
        }
        let Some(m) = wrapper_method(&e.args[1]) else {
            return Some("its handler is not get(), post() or any()".to_owned());
        };
        let Some(p) = self.route_path(&e.args[0]) else {
            return Some("its path is not a literal or a const of this file naming it".to_owned());
        };
        self.add(&m, vec![p]);
        None
    }

    fn fail(&mut self, e: &syn::ExprMethodCall, what: &str, why: &str) {
        let line = e.method.span().start().line;
        self.unreadable.push(format!(
            "{}:{line}: {} cannot read {what}: {why}",
            self.rel, self.func
        ));
    }

    fn pattern(&mut self, pat: &Pat, guard: Option<&Expr>) {
        match pat {
            Pat::Tuple(t) if t.elems.len() >= 2 => {
                if let Some(m) = method_of(&t.elems[0]) {
                    let paths = paths_of(&t.elems[1]);
                    self.add(&m, paths);
                }
            }
            Pat::Slice(_) => {
                if let Some(Expr::Path(g)) = guard
                    && let Some(id) = g.path.get_ident()
                {
                    let m = id.to_string().to_ascii_uppercase();
                    if m == "GET" || m == "POST" {
                        let paths = paths_of(pat);
                        self.add(&m, paths);
                    }
                }
            }
            Pat::Or(o) => o.cases.iter().for_each(|c| self.pattern(c, guard)),
            _ => {}
        }
    }
}

impl<'a> Visit<'a> for Routes<'_> {
    fn visit_arm(&mut self, arm: &'a syn::Arm) {
        self.pattern(&arm.pat, arm.guard.as_ref().map(|(_, g)| &**g));
        syn::visit::visit_arm(self, arm);
    }

    fn visit_expr_let(&mut self, e: &'a syn::ExprLet) {
        self.pattern(&e.pat, None);
        syn::visit::visit_expr_let(self, e);
    }

    fn visit_expr_binary(&mut self, b: &'a syn::ExprBinary) {
        if matches!(b.op, BinOp::And(_)) {
            let mut terms = Vec::new();
            conjuncts(&b.left, &mut terms);
            conjuncts(&b.right, &mut terms);
            let method = terms.iter().find_map(|t| compared_method(t));
            let paths: Vec<String> = terms.iter().filter_map(|t| compared_path(t)).collect();
            self.add(method.as_deref().unwrap_or("ANY"), paths);
            for t in terms {
                if compared_path(t).is_none() && compared_method(t).is_none() {
                    self.visit_expr(t);
                }
            }
            return;
        }
        if let Some(p) = compared_path_of(b) {
            // A path compared on its own answers whatever the method.
            self.add("ANY", vec![p]);
            return;
        }
        syn::visit::visit_expr_binary(self, b);
    }

    fn visit_expr_method_call(&mut self, e: &'a syn::ExprMethodCall) {
        match e.method.to_string().as_str() {
            "route" => {
                if let Some(why) = self.read_route(e) {
                    self.fail(e, ".route", &why);
                }
            }
            // A nested router and a service answer outside the table the
            // reader walks: reading them would list routes no walk finds.
            "nest" | "route_service" => {
                self.fail(
                    e,
                    &format!(".{}", e.method),
                    "it registers routes this cannot read",
                );
            }
            _ => {}
        }
        syn::visit::visit_expr_method_call(self, e);
    }

    fn visit_attribute(&mut self, _: &'a syn::Attribute) {}
}

/// `GET` of `get(h)`, `POST` of `post(h)`, `ANY` of `any(h)`. A chain of
/// `.fallback(handler)` and `.head(handler)` on the wrapper answers the
/// path's other methods and its HEAD with the fallback, which the
/// registration does not: they are peeled, and the method is the
/// wrapper's (#2090).
fn wrapper_method(arg: &Expr) -> Option<String> {
    let mut arg = arg;
    while let Expr::MethodCall(m) = arg {
        if m.method != "fallback" && m.method != "head" {
            return None;
        }
        arg = &m.receiver;
    }
    let Expr::Call(call) = arg else { return None };
    let Expr::Path(p) = &*call.func else {
        return None;
    };
    match p.path.get_ident()?.to_string().as_str() {
        "get" => Some("GET".to_owned()),
        "post" => Some("POST".to_owned()),
        "any" => Some("ANY".to_owned()),
        _ => None,
    }
}

impl Routes<'_> {
    /// The path a `.route` call registers: the literal, or the value of
    /// the same file's `const` naming it, with each matchit `{name}`
    /// turned into the placeholder a binding gets.
    fn route_path(&self, arg: &Expr) -> Option<String> {
        let value = match arg {
            Expr::Lit(syn::ExprLit {
                lit: Lit::Str(s), ..
            }) => s.value(),
            Expr::Path(p) => p
                .path
                .get_ident()
                .and_then(|i| self.consts.get(&i.to_string()))?
                .clone(),
            _ => return None,
        };
        let mut out = String::new();
        let mut rest = value.as_str();
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let tail = &rest[open + 1..];
            let close = tail.find('}')?;
            out.push_str(&placeholder(&tail[..close]));
            rest = &tail[close + 1..];
        }
        out.push_str(rest);
        Some(out)
    }
}

fn conjuncts<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    match e {
        Expr::Binary(b) if matches!(b.op, BinOp::And(_)) => {
            conjuncts(&b.left, out);
            conjuncts(&b.right, out);
        }
        Expr::Paren(p) => conjuncts(&p.expr, out),
        other => out.push(other),
    }
}

/// `GET` of a pattern `&Method::GET`, `ANY` of `_`.
fn method_of(pat: &Pat) -> Option<String> {
    match pat {
        Pat::Reference(r) => method_of(&r.pat),
        Pat::Path(p) => method_path(&p.path),
        Pat::Wild(_) => Some("ANY".to_owned()),
        _ => None,
    }
}

fn method_path(p: &syn::Path) -> Option<String> {
    let segs: Vec<String> = p.segments.iter().map(|s| s.ident.to_string()).collect();
    match segs.as_slice() {
        [.., m, last] if m == "Method" => Some(last.clone()),
        _ => None,
    }
}

/// `GET` of `method == Method::GET`, either way round.
fn compared_method(e: &Expr) -> Option<String> {
    let Expr::Binary(b) = e else { return None };
    if !matches!(b.op, BinOp::Eq(_)) {
        return None;
    }
    [&*b.left, &*b.right]
        .into_iter()
        .find_map(|side| match side {
            Expr::Path(p) => method_path(&p.path),
            _ => None,
        })
}

/// The literal of `path == "/health"` or `rest == "bridge.json"`.
fn compared_path(e: &Expr) -> Option<String> {
    match e {
        Expr::Binary(b) => compared_path_of(b),
        _ => None,
    }
}

fn compared_path_of(b: &syn::ExprBinary) -> Option<String> {
    if !matches!(b.op, BinOp::Eq(_)) {
        return None;
    }
    let named = |x: &Expr| match x {
        Expr::Path(p) => p
            .path
            .get_ident()
            .is_some_and(|i| i == "path" || i == "rest"),
        Expr::Unary(u) => {
            matches!(&*u.expr, Expr::Path(p) if p.path.get_ident().is_some_and(|i| i == "path" || i == "rest"))
        }
        _ => false,
    };
    let lit = |x: &Expr| match x {
        Expr::Lit(syn::ExprLit {
            lit: Lit::Str(s), ..
        }) => Some(s.value()),
        _ => None,
    };
    match (&*b.left, &*b.right) {
        (l, r) if named(l) => lit(r),
        (l, r) if named(r) => lit(l),
        _ => None,
    }
}

/// The paths a pattern stands for: a literal, a slice of segments, or
/// either of an `|`.
fn paths_of(pat: &Pat) -> Vec<String> {
    match pat {
        Pat::Lit(syn::ExprLit {
            lit: Lit::Str(s), ..
        }) => vec![s.value()],
        Pat::Or(o) => o.cases.iter().flat_map(paths_of).collect(),
        Pat::Slice(s) => {
            let mut out: Vec<String> = vec![String::new()];
            for (i, elem) in s.elems.iter().enumerate() {
                let words: Vec<String> = match elem {
                    Pat::Lit(syn::ExprLit {
                        lit: Lit::Str(s), ..
                    }) => vec![s.value()],
                    Pat::Or(o) => o.cases.iter().flat_map(paths_of).collect(),
                    Pat::Ident(id) => vec![placeholder(&id.ident.to_string())],
                    Pat::Wild(_) => vec!["<_>".to_owned()],
                    Pat::Rest(_) => vec!["<..>".to_owned()],
                    _ => return Vec::new(),
                };
                out = out
                    .into_iter()
                    .flat_map(|done| {
                        words.iter().map(move |w| {
                            if i == 0 {
                                w.clone()
                            } else {
                                format!("{done}/{w}")
                            }
                        })
                    })
                    .collect();
            }
            out
        }
        _ => Vec::new(),
    }
}

fn placeholder(binding: &str) -> String {
    let name = BINDINGS
        .iter()
        .find(|(b, _)| *b == binding)
        .map_or(binding, |(_, n)| n);
    format!("<{name}>")
}
