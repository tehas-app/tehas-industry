//! The sections and keys of `industry.toml` and `factory.toml`, read from
//! the structs the settings crate parses them into: each field of a struct
//! that derives `Deserialize` is a key, named as serde names it, and a field
//! whose type is such a struct is a section. A field skipped by serde, or
//! of the type `Gone` (a key 2.0 ignores), is none.

use syn::{Fields, GenericArgument, PathArguments, Type};

use super::code::{Code, serde_flag, serde_value};

/// The settings crate's source, where the file structs are.
pub const SOURCE: &str = "crates/settings/src/lib.rs";
/// Obeya's view of the settings, where `[annex.obeya.plant] memory`'s values are.
pub const OBEYA_VIEW: &str = "crates/settings/src/view/obeya.rs";
/// The archive's view of the settings, where the warehouse's key is named.
pub const ARCHIVE_VIEW: &str = "crates/settings/src/view/archive.rs";
/// The annex module, the one owner of the annex names (#2259): a const of
/// another crate that reads its name from there lands here for the read.
pub const ANNEX: &str = "crates/settings/src/view/annex.rs";

/// The name a map's key stands for in a section's header, by the section it
/// is under; `<name>` when it is not here.
const PLACEHOLDERS: [(&str, &str); 1] = [("fleet", "<industry>")];

/// A map of plain values whose keys the settings crate lists in consts:
/// `[models]` takes a model per role.
const KEYS_FROM: [(&str, &[&str]); 1] = [("models", &["ROLES", "DEFAULT_ROLE"])];

enum Shape<'a> {
    Leaf,
    Table(&'a syn::ItemStruct),
    Tables(&'a syn::ItemStruct),
    Map(Box<Shape<'a>>),
}

/// The lines for the file `name` (`industry.toml`), whose struct is `root`.
pub fn lines(code: &Code, name: &str, root: &str) -> Result<Vec<String>, String> {
    let s = code
        .structure(SOURCE, root)
        .ok_or_else(|| format!("{SOURCE}: no struct {root}"))?;
    let mut out = Vec::new();
    walk(code, name, &[], false, s, &mut out)?;
    Ok(out)
}

fn header(path: &[String], array: bool) -> String {
    if path.is_empty() {
        String::new()
    } else if array {
        format!("[[{}]]", path.join("."))
    } else {
        format!("[{}]", path.join("."))
    }
}

fn walk(
    code: &Code,
    file: &str,
    path: &[String],
    array: bool,
    s: &syn::ItemStruct,
    out: &mut Vec<String>,
) -> Result<(), String> {
    let Fields::Named(fields) = &s.fields else {
        return Err(format!("{SOURCE}: {} has no named fields", s.ident));
    };
    let here = header(path, array);
    for f in &fields.named {
        if serde_flag(&f.attrs, "skip") || is_gone(&f.ty) {
            continue;
        }
        let key = serde_value(&f.attrs, "rename")
            .or_else(|| f.ident.as_ref().map(ToString::to_string))
            .ok_or_else(|| format!("{SOURCE}: a field of {} has no name", s.ident))?;
        let mut sub = path.to_vec();
        sub.push(key.clone());
        match shape(code, &f.ty) {
            Shape::Leaf => out.push(setting(file, &here, &key)),
            Shape::Table(t) => section(code, file, &sub, false, t, out)?,
            Shape::Tables(t) => section(code, file, &sub, true, t, out)?,
            Shape::Map(inner) => {
                let joined = sub.join(".");
                match *inner {
                    Shape::Table(t) | Shape::Tables(t) => {
                        let ph = PLACEHOLDERS
                            .iter()
                            .find(|(p, _)| *p == joined)
                            .map_or("<name>", |(_, ph)| ph);
                        sub.push(ph.to_owned());
                        section(code, file, &sub, false, t, out)?;
                    }
                    _ => {
                        let Some((_, consts)) = KEYS_FROM.iter().find(|(p, _)| *p == joined) else {
                            return Err(format!(
                                "{SOURCE}: [{joined}] is a map of values whose keys \
                                 the surface does not know; name them in KEYS_FROM"
                            ));
                        };
                        out.push(format!("section {file} {}", header(&sub, false)));
                        for c in *consts {
                            let keys = code
                                .str_list(SOURCE, c)
                                .or_else(|_| code.str_const(SOURCE, c).map(|k| vec![k]))?;
                            for k in keys {
                                out.push(setting(file, &header(&sub, false), &k));
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn section(
    code: &Code,
    file: &str,
    path: &[String],
    array: bool,
    s: &syn::ItemStruct,
    out: &mut Vec<String>,
) -> Result<(), String> {
    out.push(format!("section {file} {}", header(path, array)));
    walk(code, file, path, array, s, out)
}

fn setting(file: &str, header: &str, key: &str) -> String {
    if header.is_empty() {
        format!("setting {file} {key}")
    } else {
        format!("setting {file} {header} {key}")
    }
}

/// The type of a key that 1.0 accepted and 2.0 ignores, settings' `Gone`.
/// Such a key is no setting of 2.x, so it stays off the surface, as 1.0's
/// ignored keys did.
const GONE: &str = "Gone";

fn is_gone(ty: &Type) -> bool {
    parts(ty).is_some_and(|(name, args)| name == GONE && args.is_empty())
}

/// The type arguments of the last segment of `ty`'s path, and its name.
fn parts(ty: &Type) -> Option<(String, Vec<&Type>)> {
    let Type::Path(p) = ty else { return None };
    let last = p.path.segments.last()?;
    let args = match &last.arguments {
        PathArguments::AngleBracketed(a) => a
            .args
            .iter()
            .filter_map(|a| match a {
                GenericArgument::Type(t) => Some(t),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Some((last.ident.to_string(), args))
}

fn shape<'a>(code: &'a Code, ty: &Type) -> Shape<'a> {
    let Some((name, args)) = parts(ty) else {
        return Shape::Leaf;
    };
    match (name.as_str(), args.as_slice()) {
        ("Option" | "Box", [inner]) => shape(code, inner),
        ("Vec", [inner]) => match shape(code, inner) {
            Shape::Table(t) => Shape::Tables(t),
            _ => Shape::Leaf,
        },
        ("BTreeMap" | "HashMap", [_, inner]) => Shape::Map(Box::new(shape(code, inner))),
        _ => match code.structure(SOURCE, &name) {
            Some(s) if serde_flag(&s.attrs, "transparent") => match &s.fields {
                Fields::Named(f) if f.named.len() == 1 => shape(code, &f.named[0].ty),
                Fields::Unnamed(f) if f.unnamed.len() == 1 => shape(code, &f.unnamed[0].ty),
                _ => Shape::Leaf,
            },
            Some(s) if derives_deserialize(s) && matches!(s.fields, Fields::Named(_)) => {
                Shape::Table(s)
            }
            _ => Shape::Leaf,
        },
    }
}

fn derives_deserialize(s: &syn::ItemStruct) -> bool {
    s.attrs.iter().any(|a| {
        a.path().is_ident("derive")
            && a.parse_args_with(
                syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|p| {
                p.iter()
                    .any(|p| p.segments.last().is_some_and(|s| s.ident == "Deserialize"))
            })
    })
}
