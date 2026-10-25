# Project traits

A factory's `MW_TRAITS` says what kind of project it works on, so a lesson
learned on one Rust project reaches the next Rust project, in this industry or
another, and no project that is not Rust. The words are `key=value`, space
separated:

```
MW_TRAITS="lang=bash lang=rust shape=platform tests=shell gate=long ui=yes"
```

## Vocabulary

The keys and values are fixed. A word outside them stops every script with
exit 78. `scripts/mw-env.sh` holds the same list for the code; the tests keep
the two in step.

| Key | Values | Says |
| --- | --- | --- |
| `lang` | any language name, lower case (`bash`, `rust`, `typescript`, `c++`) | a language the product is written in. One word per language |
| `shape` | `hello`, `api`, `monolith`, `fullstack`, `cli`, `library`, `platform` | what the product is |
| `tests` | one free word, lower case (`shell`, `cargo`, `vitest`) | how its tests run |
| `gate` | `short`, `long` | whether its gate takes minutes or tens of minutes |
| `ui` | `yes`, `no` | whether it has a user interface a run must check |

The shapes:

- `hello`: a first project or a demo, a few files.
- `api`: a service with no user interface of its own.
- `monolith`: one deployable program with its interface inside.
- `fullstack`: a front end and a back end, built and tested apart.
- `cli`: a command line program.
- `library`: code other projects import.
- `platform`: a system that runs other software, such as a factory.

A new key or shape is a change to this file and to `scripts/mw-env.sh` in one
pull request.

## Lessons by trait

`mw-mem lesson add trait:<key>=<value> ...` records a lesson for every factory
whose `MW_TRAITS` has that word, whatever its industry. `mw-mem recall` shows
it after the factory's own lessons and before the industry's.

When a trait lesson has held twice (`mw-mem export` lists it), the
`millwright-improve` review folds it into `traits/<key>-<value>.md` here, for
example `traits/lang-rust.md` or `traits/shape-fullstack.md`: one rule per
lesson, with its why. The pass reads the files for its factory's traits.

What goes in these files is generic. No installation's names, hosts,
repositories or issue numbers: those stay in the memory and in the industry's
settings repository. An example names the project kind, not the project.
