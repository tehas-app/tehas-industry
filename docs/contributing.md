# Contributing

How to work on industry alongside other sessions and machines. AGENTS.md
holds the rules; this file holds the practice that keeps them cheap.
A change of a page starts in the Interface's repository: `docs/pages.md`.

## One build directory per worktree

Work in a worktree of your own, never in a shared checkout. Give each
worktree its own `CARGO_TARGET_DIR`. Two worktrees that share one overwrite
each other's test binaries, since a workspace crate's test binary is named
by the crate, not by its source path. Cargo's lock does not stop that, so
the tests report wrong results.

Remove the build directory when the task ends: merged, abandoned or handed
back. A fresh one takes about 6 GB. With a wrapper, for example:

```sh
export CARGO_TARGET_DIR=/path/to/targets/<task>
trap 'rm -rf "$CARGO_TARGET_DIR"' EXIT
```

A directory kept across tasks on purpose goes on the host's keep list for
its cleanup job, so the job does not remove it.

Development builds carry no debug info: a panic names its file and line, a
backtrace only its functions. When you need the lines, set
`CARGO_PROFILE_DEV_DEBUG=line-tables-only` and `RUST_BACKTRACE=1` for the
command, or `CARGO_PROFILE_DEV_DEBUG=full` for a debugger. The first such run
builds the crates again, beside the ordinary build.

## Merging

A pull request merges only when its head contains the current tip of its
base and every check passed on that head. When the base has moved since
the checks ran, merge the base into the branch, push, and wait for the
checks again. Check the merged files for leftover conflict markers before
committing:

```sh
git grep -n '^<<<<<<<\|^>>>>>>>' -- . ':!vendor'
```

The gate and the architecture check read git, so run them after the commit:
a new file that is not committed is not counted.
