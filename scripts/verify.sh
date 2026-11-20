#!/usr/bin/env bash
# The gate of this repository: what must pass before a change is proposed.
#
#   scripts/verify.sh    the name lint (scripts/check-generic.sh), the format
#                        (rustfmt), the lints (clippy, every warning an
#                        error), every test of the workspace and the
#                        millwright scripts' cases
#                        (skills/millwright/scripts/test.sh)
#
# Needs cargo with rustfmt and clippy. A missing tool is a failure, not a
# skip. Cargo fetches the crates the first time it builds. Prints one line
# per step.
#
# Exit: 0 everything passed, 1 a step failed.
set -uo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1
failed=0

step() { # name command...
  local name=$1 out
  shift
  if out=$("$@" 2>&1); then
    echo "ok    $name"
  else
    echo "FAIL  $name"
    printf '%s\n' "$out" | tail -n 40 | sed 's/^/      /'
    failed=1
  fi
}

step "names and addresses (scripts/check-generic.sh)" scripts/check-generic.sh
step "format (cargo fmt --check)" cargo fmt --all --check
step "lints (cargo clippy -D warnings)" \
  cargo clippy --workspace --all-targets --locked -- -D warnings
step "tests (cargo test)" cargo test --workspace --all-targets --locked
# After the tests, whose build gives it industry-millwright. It goes when the
# scripts' cases are all in Rust (#850).
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
step "millwright scripts (skills/millwright/scripts/test.sh)" \
  env INDUSTRY_MILLWRIGHT="$target/debug/industry-millwright" \
  skills/millwright/scripts/test.sh

exit "$failed"
