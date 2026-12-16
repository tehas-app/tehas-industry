#!/usr/bin/env bash
# The gate of this repository: what must pass before a change is proposed.
#
#   scripts/verify.sh    the name lint (scripts/check-generic.sh), the format
#                        (rustfmt), the lints (clippy, every warning an
#                        error), the public item checks
#                        (scripts/architecture_checks_test.py), the gate's
#                        own cases (scripts/verify_test.sh), every test of
#                        the workspace, the models'
#                        property tests at the larger numbers their release
#                        run names, the
#                        millwright scripts' cases
#                        (skills/millwright/scripts/test.sh) and the
#                        signed v2.0.0 release on the settings of
#                        deploy/README.md, "Obeya from 2.0"
#                        (cargo xtask hop)
#   scripts/verify.sh --changed
#                        the light check of a pull request: the steps up
#                        to the tests, then the tests of the packages the
#                        change since the merge base with
#                        INDUSTRY_VERIFY_BASE (origin/main when unset)
#                        touches and of every package that depends on one
#                        (cargo xtask changed), and always xtask's, whose
#                        checks scan the whole tree. The property tests at
#                        their larger numbers, the millwright scripts' cases
#                        and the hop run when the change reaches the package
#                        they run (workshop, millwright, xtask) through its
#                        normal dependencies. A change outside crates/ and
#                        docs/ tests everything. It stops at the first step
#                        that fails and names on a "note" line what it left
#                        out.
#   scripts/verify.sh --alpha
#                        the gate of an alpha's release: the whole gate
#                        without the property tests at their larger numbers
#                        and without the hop, which std4 section 7 and the
#                        owner leave to a beta, a candidate and a final.
#
# The steps run by cost, the cheapest first. The tests run under cargo
# nextest, every test of every program in one pool; where nextest is not
# installed cargo test runs them, one program after the other, and a "note"
# line says so, except under CI, where that fails. Needs cargo with rustfmt
# and clippy, git and python3. Any other missing tool is a failure, not a
# skip. Cargo fetches the crates the first time it builds, and the hop step
# downloads the v2.0.0 release the first time it runs, keeping it in
# ~/.cache/tehas-industry-hop by tag: without the network and with nothing
# kept, that step fails and says why. Prints one line per step.
#
# Exit: 0 everything passed, 1 a step failed.
set -uo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1
failed=0
changed=0
alpha=0
[ "$#" -le 1 ] || {
  echo "usage: scripts/verify.sh [--changed | --alpha]" >&2
  exit 2
}
case "${1:-}" in
  "") ;;
  --changed) changed=1 ;;
  --alpha) alpha=1 ;;
  *)
    echo "usage: scripts/verify.sh [--changed | --alpha]" >&2
    exit 2
    ;;
esac
left=()

# Whether the step still runs: in a run that stops, a step after a failure
# is only named as left out.
runs() { # name
  if [ "$changed" = 1 ] && [ "$failed" = 1 ]; then
    left+=("$1")
    return 1
  fi
}

report() { # name status output
  if [ "$2" = 0 ]; then
    echo "ok    $1"
  else
    echo "FAIL  $1"
    printf '%s\n' "$3" | tail -n 40 | sed 's/^/      /'
    failed=1
  fi
}

step() { # name command...
  local name=$1 out rc=0
  shift
  runs "$name" || return 0
  out=$("$@" 2>&1) || rc=$?
  report "$name" "$rc" "$out"
}

# The tests step, with its output: tests is called by name, not through step.
test_step() { # name [filterset]
  local out rc=0
  runs "$1" || return 0
  out=$(tests "${2:-}" 2>&1) || rc=$?
  report "$1" "$rc" "$out"
}

# The tests: nextest where it is installed, over the filterset in $1 when
# one is given. A run of no test fails: the selection names packages that
# hold tests, and the whole workspace holds many.
tests() { # [filterset]
  local out=$tmp/tests rc=0 keep_on=(--no-fail-fast)
  # The light check stops at the first failed test; the whole gate runs
  # them all, so that one run names every fault.
  [ "$changed" = 0 ] || keep_on=()
  if cargo nextest --version >/dev/null 2>&1; then
    cargo nextest run --workspace --all-targets --locked --cargo-quiet \
      --show-progress none --status-level fail --final-status-level fail \
      --failure-output final --no-tests fail "${keep_on[@]}" ${1:+-E "$1"} >"$out" 2>&1 || rc=$?
    grep -q '^ *Summary \[' "$out" || [ "$rc" != 0 ] || rc=1
  else
    cargo test --workspace --all-targets --locked "${keep_on[@]}" >"$out" 2>&1 || rc=$?
  fi
  # The names of what failed first, then the run's own last lines: the step
  # prints forty lines of what it is given.
  if [ "$rc" != 0 ]; then
    sed -n '/^ *Summary \[/,$p' "$out" | grep -E '^ +[A-Z]+[A-Z0-9 -]* \[ *[0-9.]+s\] ' | grep -v Summary | head -n 20
    grep -E '^test .* FAILED$' "$out" | head -n 20
    tail -n 20 "$out"
  fi
  return "$rc"
}

# Whether the change reaches a package: the selection names it or one of
# its normal dependencies, the ones its programs are built from. When they
# cannot be listed, it does.
reaches() { # package
  local deps name
  case $selection in
    all) return 0 ;;
    none) return 1 ;;
  esac
  deps=$(cargo tree -q --locked -e normal -p "$1" --prefix none 2>/dev/null |
    awk '{print $1}' | sort -u) || return 0
  [ -n "$deps" ] || return 0
  while read -r name; do
    grep -qxF "$name" <<<"$deps" && return 0
  done < <(grep -oE 'rdeps\(=[^)]+\)' <<<"$selection" | sed -E 's/rdeps\(=(.*)\)/\1/')
  return 1
}

tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT

if ! cargo nextest --version >/dev/null 2>&1; then
  if [ -n "${CI:-}" ]; then
    echo "FAIL  the test runner (cargo nextest is not installed)"
    failed=1
  else
    echo "note  cargo nextest is not installed: cargo test runs the test programs one after the other"
  fi
fi

step "names and addresses (scripts/check-generic.sh)" scripts/check-generic.sh
step "format (cargo fmt --check)" cargo fmt --all --check
step "lints (cargo clippy -D warnings)" \
  cargo clippy --workspace --all-targets --locked -- -D warnings
step "the public item checks (scripts/architecture_checks_test.py)" \
  python3 -I scripts/architecture_checks_test.py
step "the gate's own cases (scripts/verify_test.sh)" scripts/verify_test.sh
# The selection of the change builds xtask, so it comes after the cheap
# checks, and not at all once one of them has failed.
selection=all
if [ "$changed" = 1 ] && [ "$failed" = 0 ]; then
  base=${INDUSTRY_VERIFY_BASE:-origin/main}
  if ! selection=$(cargo run -q -p xtask --locked -- changed "$base" 2>"$tmp/sel"); then
    echo "note  the selection failed, so every test runs: $(tail -n 1 "$tmp/sel")"
    selection=all
  fi
  echo "note  the change since $base: $selection"
fi
case $selection in
  none) echo "skip  tests (the change touches no package and no document a test reads)" ;;
  all) test_step "tests (cargo nextest)" ;;
  # xtask's checks scan the whole tree, whatever the change.
  "filter "*) test_step "tests of the change, of what depends on it and of xtask (cargo nextest)" "${selection#filter } | rdeps(=xtask)" ;;
  *)
    echo "FAIL  tests (the selection is not one the gate knows: $selection)"
    failed=1
    ;;
esac
if [ "$alpha" = 0 ] && reaches workshop; then
  # Each property of the page models' tests at the larger number it names,
  # the release gate's run of std4's R13 (docs/architecture.md, #2438). The
  # pull request's run of a hundred cases of each rides the tests step above;
  # the runner takes only this word for the setting and refuses any other.
  step "the property tests at their larger numbers (node)" \
    env INDUSTRY_PROPERTY_RUNS=release \
    cargo test -q -p workshop --test it --locked islands::the_property_files_run_at_their_larger_numbers
fi
# After the tests, whose build gives it industry-millwright. It goes when the
# scripts' cases are all in Rust (#850).
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
if reaches millwright; then
  step "millwright scripts (skills/millwright/scripts/test.sh)" \
    env INDUSTRY_MILLWRIGHT="$target/debug/industry-millwright" \
    skills/millwright/scripts/test.sh
fi
if [ "$alpha" = 1 ]; then
  echo "skip  the property tests at their larger numbers and the hop (an alpha: a beta runs them)"
elif reaches xtask; then
  # A host on 2.0 follows the guide with 2.0's program: it must read each
  # state before the upgrade and refuse the one in 2.1's names (#2335).
  step "the 2.0 release on the guide from 2.0 (cargo xtask hop)" \
    cargo run -q -p xtask --locked -- hop
fi
if [ "${#left[@]}" -gt 0 ]; then
  printf -v why '%s; ' "${left[@]}"
  echo "note  stopped at the first failure, not run: ${why%; }"
fi

exit "$failed"
