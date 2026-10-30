# The map of cruft

Where each kind of project leaves what it no longer needs. `../SKILL.md` is the
method and rarely changes. These files are the knowledge, and they grow: a new
place is a new entry and touches nothing else.

## The files

| File | Holds | Read when |
| --- | --- | --- |
| `adapter-<name>.md` | What the factory platform leaves, for `MW_ADAPTER=<name>` | Always, for that adapter |
| `<key>-<value>.md` | What a kind of project leaves, one file per trait word from `../../millwright/traits/README.md` (`lang-rust.md`, `shape-fullstack.md`) | The factory's `MW_TRAITS` has the word |

A trait with nothing learned yet has no file. What is true of one factory goes
in `cruft.md` in that factory's folder in the settings repository, in the same
form. The files here are public and generic: no installation's names, hosts,
repositories or issue numbers.

## An entry

```
## <what it is>

- **Where:** the path, with `<issue>` and `<name>` for what varies.
- **Made by:** what leaves it, and in which ending (a clean end, a park, a kill).
- **Size:** what was seen, as a range.
- **Taken by:** the cleaner, at what age; or nothing.
- **Do:** wait, ask a person (with the exact command), or file a finding.
- **Check first:** what must be true before anyone removes it.
```

"Taken by" must be read in the factory's manual or code, not assumed. "Check
first" is the part that protects work: when it cannot be stated, the place is a
person's call.
