//! What the world's minor 3.1.0 added to 3.0.0, and the world without it.
//! One owner for both sides of the host: the build recipe writes the
//! host's typed view of the world without these exports, so a component
//! built for 3.0.0 still instantiates (wasmtime looks every export of the
//! typed view up when it makes the instance), and xtask adapter-component
//! holds such a component to the world as 3.0.0 gave it. A method left out
//! that the host serves, as the runs, is called off the instance by its
//! name, and a component that exports none of it is refused before it is
//! entered; the host's ports answer each of the rest `refused` of
//! `unsupported` until the host serves it. Plain std alone: the build
//! recipe compiles this file too.

/// The version a component of the older minor names.
pub const BASE: &str = "3.0.0";

/// The methods 3.1.0 added to resources 3.0.0 had: the resource and the
/// method, as the WIT names them.
pub const METHODS: [(&str, &str); 9] = [
    ("tickets", "parts-since"),
    ("tickets", "label-names"),
    ("blueprints", "untold"),
    ("code-host", "untold"),
    ("code-host", "diff"),
    ("code-host", "merge-ways"),
    ("code-host-writes", "set-draft"),
    ("code-host-writes", "merge-as"),
    ("board", "work-items"),
];

/// The resources 3.1.0 added to the site.
pub const RESOURCES: [&str; 1] = ["runs"];

/// The types of the outcome interface 3.1.0 added to the site's `use`.
pub const TYPES: [&str; 8] = [
    "label-names",
    "merge-ways",
    "part-since",
    "run",
    "run-filter",
    "run-id",
    "took-run",
    "untold",
];

/// The interface the pieces stand in.
const SITE: &str = "interface site {";

/// The use line of the site that names the outcome types.
const USE: &str = "  use outcome.{";

/// `wit`, the text of `adapter.wit`, without what 3.1.0 added. A world
/// that holds none of it, as 3.0.0 does, comes back as it is. A world
/// that holds some and not the rest, or a piece twice, is drift, and the
/// error says how many of each it found.
pub fn older(wit: &str) -> Result<String, String> {
    let lines: Vec<&str> = wit.lines().collect();
    let start = lines
        .iter()
        .position(|l| *l == SITE)
        .ok_or("the world has no site")?;
    let end = (start..lines.len())
        .find(|&i| lines[i] == "}")
        .ok_or("the site does not close")?;
    let mut cut = vec![false; lines.len()];
    let mut counts = Vec::new();
    for (resource, method) in METHODS {
        let found = resource_at(&lines, start, end, resource)
            .map(|(open, close)| {
                let head = format!("    {method}: func(");
                (open..close)
                    .filter(|&i| lines[i].starts_with(&head))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        counts.push((format!("{resource}.{method}"), found.len()));
        if let [at] = found[..] {
            mark(&mut cut, docs(&lines, at, "    ///"), at);
        }
    }
    for resource in RESOURCES {
        let found = resource_at(&lines, start, end, resource);
        counts.push((format!("resource {resource}"), usize::from(found.is_some())));
        if let Some((open, close)) = found {
            let mut from = docs(&lines, open, "  ///");
            if from > 0 && lines[from - 1].is_empty() {
                from -= 1;
            }
            mark(&mut cut, from, close);
        }
    }
    let uses: Vec<usize> = (start..end)
        .filter(|&i| lines[i].starts_with(USE))
        .collect();
    let [use_at] = uses[..] else {
        return Err(format!("the site has {} use lines of outcome", uses.len()));
    };
    let names = lines[use_at]
        .strip_prefix(USE)
        .and_then(|l| l.strip_suffix("};"))
        .ok_or("the site's use line does not read")?;
    let names: Vec<&str> = names.split(", ").collect();
    for t in TYPES {
        counts.push((
            format!("type {t}"),
            names.iter().filter(|n| **n == t).count(),
        ));
    }
    let whole = counts.iter().all(|(_, n)| *n == 1);
    if !whole && counts.iter().any(|(_, n)| *n != 0) {
        let said: Vec<String> = counts.iter().map(|(p, n)| format!("{p}: {n}")).collect();
        return Err(format!(
            "what 3.1.0 added is half in the world: {}",
            said.join(", ")
        ));
    }
    if !whole {
        return Ok(wit.to_string());
    }
    let kept: Vec<&str> = names.into_iter().filter(|n| !TYPES.contains(n)).collect();
    let use_line = format!("{USE}{}}};", kept.join(", "));
    let mut out = String::with_capacity(wit.len());
    for (i, line) in lines.iter().enumerate() {
        if cut[i] {
            continue;
        }
        out.push_str(if i == use_at { &use_line } else { line });
        out.push('\n');
    }
    if !wit.ends_with('\n') {
        out.pop();
    }
    Ok(out)
}

/// The lines of the resource `name` in the site, its head and its
/// closing line.
fn resource_at(lines: &[&str], start: usize, end: usize, name: &str) -> Option<(usize, usize)> {
    let head = format!("  resource {name} {{");
    let open = (start..end).find(|&i| lines[i] == head)?;
    let close = (open..end).find(|&i| lines[i] == "  }")?;
    Some((open, close))
}

/// The first line of the doc comment just above line `at`, or `at`.
fn docs(lines: &[&str], at: usize, prefix: &str) -> usize {
    let mut from = at;
    while from > 0 && lines[from - 1].starts_with(prefix) {
        from -= 1;
    }
    from
}

/// Marks the lines `from` to `to`, both in, to be cut.
fn mark(cut: &mut [bool], from: usize, to: usize) {
    for c in &mut cut[from..=to] {
        *c = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORLD: &str = include_str!("../../../api/adapter/adapter.wit");

    #[test]
    fn the_older_world_has_none_of_what_the_minor_added() {
        let old = older(WORLD).unwrap();
        for (resource, method) in METHODS {
            assert!(
                !old.contains(&format!("    {method}: func(")),
                "{resource}.{method}"
            );
        }
        assert!(!old.contains("  resource runs {"));
        let line = old.lines().find(|l| l.starts_with(USE)).unwrap();
        for t in TYPES {
            assert!(!line.contains(&format!(" {t},")), "{t}");
        }
        // The outcome interface keeps the types: a component of the older
        // minor imports less of it, which the host's import allows.
        assert!(old.contains("  record took-run {"));
        // What 3.0.0 had stays, the code host's own reads among them.
        assert!(old.contains("    merge: func(no: change-no, head: commit-id, how: merge-how)"));
        assert!(old.contains("  resource board {"));
    }

    #[test]
    fn the_older_world_is_left_as_it_is() {
        let old = older(WORLD).unwrap();
        assert_eq!(older(&old).unwrap(), old);
    }

    #[test]
    fn a_world_with_half_of_the_minor_is_drift() {
        let old = older(WORLD).unwrap();
        let half = WORLD.replacen("  resource runs {", "  resource ran {", 1);
        let why = older(&half).unwrap_err();
        assert!(why.contains("resource runs: 0"), "{why}");
        assert!(older(&old.replacen("  use outcome.{", "  use outcome.{run, ", 1)).is_err());
    }
}
