//! The routes a server's handler answers, read from its match arms and its
//! conditions. Three shapes are read, as the servers write them:
//!
//! - a tuple of a method and a path: `(&Method::GET, "/obeya/who")`, or with
//!   the path's segments, `(&Method::POST, ["ticket", n, "act"])`, in a
//!   match arm or an `if let`;
//! - a slice of segments with a guard naming the method, `["f", project] if
//!   get`;
//! - a chain of conditions, `method == Method::POST && path == "/wizard/take"`.
//!
//! A literal path that starts with `/` is whole; segments and other literals
//! go after the handler's prefix. A binding in a segment is a placeholder
//! (`n` is `<n>`), and `_` as the method is any.

use std::collections::BTreeSet;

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
    let mut v = Routes {
        prefix,
        out: BTreeSet::new(),
    };
    f.block.visit_with(&mut v);
    if v.out.is_empty() {
        return Err(format!("{rel}: {func} answers no route this can read"));
    }
    Ok(v.out)
}

struct Routes<'p> {
    prefix: &'p str,
    out: BTreeSet<String>,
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

    fn visit_attribute(&mut self, _: &'a syn::Attribute) {}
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
