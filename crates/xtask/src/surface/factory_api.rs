//! The public items of the `factory-api` crate: what is `pub` at the top of
//! each of its modules, the `pub` fields of its structs, the variants of its
//! enums and the `pub` methods of its inherent `impl`s. Trait impls and
//! `pub(crate)` items are not public names.

use syn::{Fields, ImplItem, Item, Type, Visibility};

use super::code::{Code, is_test};

/// The crate's modules: the file, and the path its items are named under.
pub const MODULES: [(&str, &str); 8] = [
    ("crates/factory-api/src/lib.rs", ""),
    ("crates/factory-api/src/disk.rs", "disk::"),
    ("crates/factory-api/src/fake.rs", "fake::"),
    ("crates/factory-api/src/factory.rs", "factory::"),
    ("crates/factory-api/src/mcp.rs", "mcp::"),
    (
        "crates/factory-api/src/settings_rules.rs",
        "settings_rules::",
    ),
    ("crates/factory-api/src/session.rs", "session::"),
    ("crates/factory-api/src/store.rs", "store::"),
];

fn public(v: &Visibility) -> bool {
    matches!(v, Visibility::Public(_))
}

pub fn lines(code: &Code) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (rel, module) in MODULES {
        let file = code.file(rel)?;
        for item in &file.items {
            unread(item, rel, module)?;
            item_lines(item, module, &mut out);
        }
    }
    if out.is_empty() {
        return Err("factory-api: no public item".into());
    }
    Ok(out
        .into_iter()
        .map(|l| format!("factory-api {l}"))
        .collect())
}

/// A public item whose names this does not read: a module in a file of its
/// own that is not in [`MODULES`], or a `pub use`. Its names would be left
/// off the surface without a word, so the generator stops instead.
fn unread(item: &Item, rel: &str, module: &str) -> Result<(), String> {
    match item {
        Item::Mod(md) if public(&md.vis) && md.content.is_none() => {
            let path = format!("{module}{}::", md.ident);
            if MODULES.iter().any(|(_, m)| *m == path) {
                Ok(())
            } else {
                Err(format!(
                    "{rel}: pub mod {} is not read; add its file to factory_api::MODULES",
                    md.ident
                ))
            }
        }
        Item::Use(u) if public(&u.vis) => Err(format!(
            "{rel}: a pub use is not read; list what it exports in factory_api.rs"
        )),
        _ => Ok(()),
    }
}

fn item_lines(item: &Item, m: &str, out: &mut Vec<String>) {
    match item {
        Item::Const(c) if public(&c.vis) => out.push(format!("const {m}{}", c.ident)),
        Item::Static(s) if public(&s.vis) => out.push(format!("static {m}{}", s.ident)),
        Item::Fn(f) if public(&f.vis) && !is_test(&f.attrs) => {
            out.push(format!("fn {m}{}", f.sig.ident));
        }
        Item::Type(t) if public(&t.vis) => out.push(format!("type {m}{}", t.ident)),
        Item::Trait(t) if public(&t.vis) => out.push(format!("trait {m}{}", t.ident)),
        Item::Struct(s) if public(&s.vis) => {
            out.push(format!("struct {m}{}", s.ident));
            match &s.fields {
                Fields::Named(f) => {
                    for field in f.named.iter().filter(|f| public(&f.vis)) {
                        if let Some(id) = &field.ident {
                            out.push(format!("field {m}{}::{id}", s.ident));
                        }
                    }
                }
                Fields::Unnamed(f) => {
                    for (i, _) in f.unnamed.iter().enumerate().filter(|(_, f)| public(&f.vis)) {
                        out.push(format!("field {m}{}::{i}", s.ident));
                    }
                }
                Fields::Unit => {}
            }
        }
        Item::Enum(e) if public(&e.vis) => {
            out.push(format!("enum {m}{}", e.ident));
            for v in &e.variants {
                out.push(format!("variant {m}{}::{}", e.ident, v.ident));
            }
        }
        Item::Impl(i) if i.trait_.is_none() && !is_test(&i.attrs) => {
            let Type::Path(p) = &*i.self_ty else { return };
            let Some(ty) = p.path.segments.last() else {
                return;
            };
            for ii in &i.items {
                match ii {
                    ImplItem::Fn(f) if public(&f.vis) => {
                        out.push(format!("method {m}{}::{}", ty.ident, f.sig.ident));
                    }
                    ImplItem::Const(c) if public(&c.vis) => {
                        out.push(format!("const {m}{}::{}", ty.ident, c.ident));
                    }
                    _ => {}
                }
            }
        }
        Item::Mod(md) if public(&md.vis) && !is_test(&md.attrs) => {
            if let Some((_, inner)) = &md.content {
                let sub = format!("{m}{}::", md.ident);
                for i in inner {
                    item_lines(i, &sub, out);
                }
            }
        }
        _ => {}
    }
}
