#!/usr/bin/env bash
# Runs the tests of one file for pi-rukas's lean driver (.pi/work.json
# verify.test). Cargo cannot run a test file by path, so this maps the file
# to its crate and test target.
#
#   bash .pi/lean-test.sh <file>    the file relative to the repository root
#
#   crates/<crate>/tests/<target>/<module>.rs
#       cargo test --locked -p <crate> --test <target> <module>::
#       A new module not yet declared in <target>/main.rs is declared for
#       this run only, and main.rs is put back afterwards.
#   crates/<crate>/tests/<target>.rs
#       cargo test --locked -p <crate> --test <target>
#   anything else, the driver's runner probe included
#       checks that cargo runs, and runs no test
#
# Exit: cargo's status, or 0 when there is no test to run.
set -uo pipefail

file=${1:?usage: bash .pi/lean-test.sh <file>}
cd "$(dirname "$0")/.." || exit 1

if [[ $file =~ ^crates/([a-z0-9_-]+)/tests/([a-z0-9_]+)/([a-z0-9_]+)\.rs$ ]] &&
  [[ ${BASH_REMATCH[3]} != main ]] && [[ -f crates/${BASH_REMATCH[1]}/tests/${BASH_REMATCH[2]}/main.rs ]]; then
  crate=${BASH_REMATCH[1]} target=${BASH_REMATCH[2]} module=${BASH_REMATCH[3]}
  main=crates/$crate/tests/$target/main.rs
  if ! grep -Eq "^[[:space:]]*(pub[[:space:]]+)?mod[[:space:]]+${module}[[:space:]]*;" "$main"; then
    kept=$(mktemp) || exit 1
    cp "$main" "$kept" || exit 1
    trap 'cp "$kept" "$main"; rm -f "$kept"' EXIT
    trap 'exit 130' INT TERM
    printf 'mod %s;\n' "$module" >>"$main"
  fi
  cargo test --locked -p "$crate" --test "$target" "$module::"
elif [[ $file =~ ^crates/([a-z0-9_-]+)/tests/([a-z0-9_]+)\.rs$ ]]; then
  cargo test --locked -p "${BASH_REMATCH[1]}" --test "${BASH_REMATCH[2]}"
else
  echo "lean-test: $file is not a test file of a crate; no test run" >&2
  cargo --version >/dev/null
fi
