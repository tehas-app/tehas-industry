#!/usr/bin/env bash
# The gate's own cases: scripts/verify.sh run in a scratch copy whose steps
# and cargo are stubs. It checks the order, the stop of --changed at the
# first failure, the selection the tests run, and what stands in for a
# missing nextest. Run by scripts/verify.sh; needs bash, git and python3.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d) || exit 1
trap 'rm -rf "$T"' EXIT
export T
failures=0 cases=0

tree=$T/tree
mkdir -p "$tree/scripts" "$tree/skills/millwright/scripts" "$T/bin"
cp "$root/scripts/verify.sh" "$tree/scripts/"
for s in scripts/check-generic.sh scripts/verify_test.sh skills/millwright/scripts/test.sh; do
  printf '%s\n' '#!/usr/bin/env bash' "echo ran $s >>\"\$T/calls\"" >"$tree/$s"
done
echo 'pass' >"$tree/scripts/architecture_checks_test.py"
chmod +x "$tree/scripts/"*.sh "$tree/skills/millwright/scripts/test.sh"

cat >"$T/bin/cargo" <<'EOF'
#!/usr/bin/env bash
case "$*" in
  "nextest --version") [ ! -e "$T/on.no-nextest" ] ;;
  *" -- changed "*) echo "$*" >>"$T/calls"; [ ! -e "$T/on.sel-fails" ] || { echo "no merge base" >&2; exit 1; }; cat "$T/selection" ;;
  tree*) cat "$T/deps" 2>/dev/null ;;
  fmt*) echo "$*" >>"$T/calls"; [ ! -e "$T/on.fmt" ] ;;
  "nextest run"*)
    echo "$*" >>"$T/calls"
    [ -e "$T/on.no-summary" ] || echo "     Summary [   1.000s] 3 tests run: 3 passed, 0 skipped"
    [ ! -e "$T/on.tests" ] || { echo "        FAIL [   0.1s] crate tests::bad"; exit 100; }
    ;;
  *) echo "$*" >>"$T/calls" ;;
esac
EOF
chmod +x "$T/bin/cargo"

run() { # args...: runs the gate in the scratch copy, sets out and rc
  rm -f "$T/calls"
  rc=0
  out=$(cd "$tree" && PATH="$T/bin:$PATH" scripts/verify.sh "$@" 2>&1) || rc=$?
  calls=$(cat "$T/calls" 2>/dev/null)
}
fresh() { rm -f "$T"/on.* "$T/deps"; echo all >"$T/selection"; unset CI; }
check() { # what condition...
  local what=$1
  shift
  cases=$((cases + 1))
  if ! "$@"; then
    echo "FAILED: $what"
    printf '%s\n' "$out" | sed 's/^/    /'
    failures=$((failures + 1))
  fi
}
has() { grep -qF -- "$2" <<<"$1"; }
lacks() { ! grep -qF -- "$2" <<<"$1"; }

fresh
run
check "the whole gate passes and runs every step" [ "$rc" = 0 ]
check "the cheap steps run before the tests" [ "$(grep -n '^fmt' <<<"$calls" | cut -d: -f1)" -lt "$(grep -n '^nextest run' <<<"$calls" | cut -d: -f1)" ]
check "the whole gate runs the property tests and the hop" has "$calls" "-- hop"
check "the whole gate runs the property tests at their larger numbers" has "$calls" "the_property_files_run_at_their_larger_numbers"
check "the whole gate runs the millwright cases" has "$calls" "ran skills/millwright/scripts/test.sh"
check "the whole gate filters no test" lacks "$(grep '^nextest run' <<<"$calls")" " -E "
check "the whole gate runs every test after a failure" has "$(grep '^nextest run' <<<"$calls")" "--no-fail-fast"

fresh
touch "$T/on.fmt"
run --changed
check "a failure fails the light check" [ "$rc" = 1 ]
check "the light check stops at the first failure" lacks "$calls" "clippy"
check "the light check names what it left out" has "$out" "note  stopped at the first failure, not run: lints"
check "nothing after the failure ran" lacks "$calls" "nextest run"
check "a light check that failed a cheap step builds no selection" lacks "$calls" "-- changed"

fresh
run --changed
check "a light check that passed the cheap steps selects the change after them" has "$calls" "-- changed"
check "and only after them" [ "$(grep -n -- '-- changed' <<<"$calls" | cut -d: -f1)" -gt "$(grep -n '^fmt' <<<"$calls" | cut -d: -f1)" ]

fresh
touch "$T/on.fmt"
run
check "the whole gate goes on after a failure" has "$calls" "nextest run"
check "the whole gate still fails" [ "$rc" = 1 ]

fresh
echo "filter rdeps(=settings) | rdeps(=workshop)" >"$T/selection"
printf '%s\n' millwright serde >"$T/deps"
run --changed
check "the light check runs the selection and xtask with nextest" has "$calls" "-E rdeps(=settings) | rdeps(=workshop) | rdeps(=xtask)"
check "a selection that does not reach a program runs none of its checks" lacks "$calls" "-- hop"
check "nor the property tests" lacks "$calls" "the_property_files_run_at_their_larger_numbers"
check "nor the millwright cases" lacks "$calls" "ran skills/millwright"
check "the light check passes" [ "$rc" = 0 ]
check "the light check stops at the first failed test" lacks "$(grep '^nextest run' <<<"$calls")" "--no-fail-fast"
printf '%s\n' millwright settings serde >"$T/deps"
run --changed
check "a selection that reaches millwright runs its cases" has "$calls" "ran skills/millwright/scripts/test.sh"
check "and the hop, whose xtask reaches the same packages" has "$calls" "-- hop"
rm -f "$T/deps"
run --changed
check "a list of packages that cannot be read runs every check it guards" has "$calls" "ran skills/millwright/scripts/test.sh"
check "the hop too" has "$calls" "-- hop"
echo "filter rdeps(=odd.name)" >"$T/selection"
printf '%s\n' millwright odd.name >"$T/deps"
run --changed
check "a package name with a dot is read, not passed over" has "$calls" "ran skills/millwright/scripts/test.sh"

fresh
echo none >"$T/selection"
run --changed
check "a change of nothing a test reads runs no test" lacks "$calls" "nextest run"
check "and says so" has "$out" "skip  tests"
check "and still runs the lints" has "$calls" "clippy"

fresh
touch "$T/on.sel-fails"
run --changed
check "a selection that fails runs every test" has "$out" "the selection failed, so every test runs"
check "with no filter" lacks "$(grep '^nextest run' <<<"$calls")" " -E "

fresh
echo "something else" >"$T/selection"
run --changed
check "a selection the gate does not know fails it" [ "$rc" = 1 ]

fresh
touch "$T/on.tests"
run --changed
check "a failed test fails the gate and is named" has "$out" "crate tests::bad"
check "with exit 1" [ "$rc" = 1 ]

fresh
touch "$T/on.no-summary"
run
check "a nextest run that prints no summary fails" [ "$rc" = 1 ]

fresh
touch "$T/on.no-nextest"
run
check "without nextest cargo test runs the tests" has "$calls" "test --workspace --all-targets --locked --no-fail-fast"
check "and a note says so" has "$out" "note  cargo nextest is not installed"
check "and the gate passes off CI" [ "$rc" = 0 ]
CI=true run
check "under CI a missing nextest fails the gate" has "$out" "FAIL  the test runner"
check "with exit 1" [ "$rc" = 1 ]

fresh
run --alpha
check "an alpha's gate passes" [ "$rc" = 0 ]
check "and runs every test" has "$(grep '^nextest run' <<<"$calls")" "--no-fail-fast"
check "but not the property tests at their larger numbers" lacks "$calls" "the_property_files_run_at_their_larger_numbers"
check "nor the hop" lacks "$calls" "-- hop"
check "and says so" has "$out" "skip  the property tests at their larger numbers and the hop"
check "the millwright cases still run" has "$calls" "ran skills/millwright/scripts/test.sh"

fresh
run --all
check "an unknown word is a usage error" [ "$rc" = 2 ]
run --alpha --changed
check "two words are a usage error" [ "$rc" = 2 ]

echo "verify_test.sh: $cases cases, $failures failed"
[ "$failures" = 0 ]
