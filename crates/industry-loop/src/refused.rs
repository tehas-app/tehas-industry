//! What the loop does with a factory refused for its own files
//! (`settings::load_each`): the other factories go on, and the refused one
//! is read as a factory that did not answer. What it runs still counts
//! against its pool, it gets no limit, and the one it holds expires
//! (AGENTS.md rule 2).

use settings::Settings;

/// Puts back into `current`, for each factory it refuses, that factory as
/// `last` had it: the settings of the last turn that set limits. The turn then
/// counts what the factory runs and sets it no limit (`tick`). The error
/// names the refused factories `last` has no copy of: what they run cannot be
/// counted against a pool, so the turn sets no limit at all.
pub fn keep_last(current: &mut Settings, last: Option<&Settings>) -> Result<(), Vec<String>> {
    let mut missing = Vec::new();
    for name in current.refused.keys() {
        match last.and_then(|l| l.factories.get(name)) {
            Some(f) => {
                current.factories.insert(name.clone(), f.clone());
            }
            None => missing.push(name.clone()),
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing)
    }
}

/// The lines that say each factory `refused` holds, with its problems.
pub fn lines(refused: &settings::Refused) -> Vec<String> {
    refused
        .iter()
        .flat_map(|(name, problems)| {
            std::iter::once(format!(
                "factories/{name} is refused for its own files; the others go on:"
            ))
            .chain(problems.iter().map(|p| format!("  {p}")))
        })
        .collect()
}
