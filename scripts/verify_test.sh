#!/usr/bin/env bash
# The gate's own cases: scripts/verify.sh run in a scratch copy whose steps
# and cargo are stubs. It checks the order, the stop of --changed at the
# first failure, the selection the tests run, what stands in for a
# missing nextest, and what the red list of the alpha stage tolerates.
# Run by scripts/verify.sh; needs bash, git and python3.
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
echo 'pass' >"$tree/scripts/riphub_count_test.py"
echo 'pass' >"$tree/scripts/lean_roster_test.py"
echo 'pass' >"$tree/scripts/collect_changelog_test.py"
chmod +x "$tree/scripts/"*.sh "$tree/skills/millwright/scripts/test.sh"

cat >"$T/bin/cargo" <<'EOF'
#!/usr/bin/env bash
case "$*" in
  "nextest --version") [ ! -e "$T/on.no-nextest" ] ;;
  *" -- changed "*) echo "$*" >>"$T/calls"; [ ! -e "$T/on.sel-fails" ] || { echo "no merge base" >&2; exit 1; }; cat "$T/selection" ;;
  "tree "*" -p millwright "*) cat "$T/deps.millwright" 2>/dev/null || cat "$T/deps" 2>/dev/null ;;
  "tree "*" -p interface "*) cat "$T/deps.interface" 2>/dev/null || cat "$T/deps" 2>/dev/null ;;
  "tree "*" -p industry "*) cat "$T/deps.industry" 2>/dev/null || cat "$T/deps" 2>/dev/null ;;
  tree*) cat "$T/deps" 2>/dev/null ;;
  fmt*) echo "$*" >>"$T/calls"; [ ! -e "$T/on.fmt" ] ;;
  "nextest run"*)
    echo "$*" >>"$T/calls"
    [ ! -e "$T/before" ] || cat "$T/before"
    # As the tests that need a sandbox do. nextest puts spaces before the words.
    if [ -e "$T/on.no-sandbox-tests" ]; then
      [ "${MW_REQUIRE_SANDBOX:-}" != 1 ] || { echo "        FAIL [   0.1s] crate tests::sandboxed"; exit 100; }
      printf '    %s\n' '*** SKIPPED: one: no sandbox ***' '*** SKIPPED two: no sandbox ***'
    fi
    [ -e "$T/on.no-summary" ] || echo "     Summary [   1.000s] 3 tests run: 3 passed, 0 skipped"
    [ ! -e "$T/reds" ] || { cat "$T/reds"; exit 100; }
    [ ! -e "$T/on.tests" ] || { echo "        FAIL [   0.1s] crate tests::bad"; exit 100; }
    ;;
  "test --workspace"*)
    echo "sandbox ${MW_REQUIRE_SANDBOX:-}: $*" >>"$T/calls"
    [ ! -e "$T/redtest" ] || { cat "$T/redtest"; exit 100; }
    ;;
  *"-- hop 2.1"*)
    echo "$*" >>"$T/calls"
    [ ! -e "$T/on.hop" ] || { echo "red"; exit 1; }
    [ -e "$T/on.no-sandbox" ] || exit 0
    # As the hops do (crates/xtask/src/hop.rs).
    [ "${MW_REQUIRE_SANDBOX:-}" != 1 ] || { echo "FAIL  the hop from 2.1: no sandbox"; exit 1; }
    printf '%s\n' "SKIPPED the hop from 2.1, nothing of it was run: no sandbox" "ok a part of 2.2"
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
fresh() {
  rm -f "$T"/on.* "$T/deps" "$T/deps.industry" "$T/deps.interface" "$T/deps.millwright" "$T/reds" "$T/redtest" "$T/before"
  rm -rf "$tree/.tehas"
  echo all >"$T/selection"
  unset CI
}
# The red list the tests step reads, with these lines.
mklist() {
  mkdir -p "$tree/.tehas"
  printf '%s\n' "$@" >"$tree/.tehas/riphub-red.list"
}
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
check "the whole gate runs the hop from 2.0" has "$calls" "-- hop 2.0"
check "and those from 2.1, 2.2 and 2.3, in one run" has "$calls" "-- hop 2.1 2.2 2.3"
check "the whole gate runs no property step: the Interface's gate runs them" lacks "$calls" "the_property_files_run_at_their_larger_numbers"
check "the whole gate runs the millwright cases" has "$calls" "ran skills/millwright/scripts/test.sh"
check "the whole gate filters no test" lacks "$(grep '^nextest run' <<<"$calls")" " -E "
check "the whole gate runs every test after a failure" has "$(grep '^nextest run' <<<"$calls")" "--no-fail-fast"

hops="this tree on the settings and the state of 2.1 2.2 2.3 (cargo xtask hop)"
check "a step that ran whole is ok" has "$out" "ok    $hops"

# A hop that has no sandbox: the whole gate, which lets out a beta, a candidate and
# a final, fails, whatever its caller has set, and the light check says skip.
fresh
touch "$T/on.no-sandbox"
run
check "the whole gate fails without a sandbox" [ "$rc" = 1 ]
check "and says why" has "$out" "      FAIL  the hop from 2.1: no sandbox"
check "and says ok to no hop that did not run" lacks "$out" "ok    $hops"
export MW_REQUIRE_SANDBOX=0
run
check "no caller lets the whole gate off" [ "$rc" = 1 ]
unset MW_REQUIRE_SANDBOX
run --changed
check "a step that left something out does not fail the light check" [ "$rc" = 0 ]
check "it is a skip" has "$out" "skip  $hops"
check "and never ok" lacks "$out" "ok    $hops"
check "what it left out is told" has "$out" "      SKIPPED the hop from 2.1, nothing of it was run: no sandbox"
check "and the rest is not" lacks "$out" "a part of 2.2"
# On GitHub a workflow can give the hops to a job of their own. Its name counts
# there alone, and for the whole gate alone.
export INDUSTRY_HOPS_JOB=hops GITHUB_ACTIONS=false
run
check "a name of a job lets no gate off outside GitHub" [ "$rc" = 1 ]
export GITHUB_ACTIONS=true
run
check "where a job has the hops, the whole gate passes without a sandbox" [ "$rc" = 0 ]
check "it runs none" lacks "$calls" "-- hop"
check "and says who does" has "$out" "skip  the hops from the released versions: the job hops of this workflow runs them all"
run --changed
check "the light check still runs its own" has "$calls" "-- hop 2.1 2.2"
unset INDUSTRY_HOPS_JOB
run
check "with no job named, a run on GitHub fails without a sandbox" [ "$rc" = 1 ]
unset GITHUB_ACTIONS
# The tests that need a sandbox go the same ways. The hops have theirs here.
rm "$T/on.no-sandbox"
touch "$T/on.no-sandbox-tests"
left="tests that need a sandbox"
run
check "the whole gate fails where the tests find no sandbox" [ "$rc" = 1 ]
check "and names the test" has "$out" "crate tests::sandboxed"
export MW_REQUIRE_SANDBOX=0
run
check "no caller lets the tests off" [ "$rc" = 1 ]
unset MW_REQUIRE_SANDBOX
touch "$T/on.no-nextest"
run
check "without nextest they are asked for too" has "$calls" "sandbox 1: test --workspace"
rm "$T/on.no-nextest"
run --changed
check "the light check passes without them" [ "$rc" = 0 ]
check "and says how many" has "$out" "skip  2 $left"
export INDUSTRY_HOPS_JOB=hops GITHUB_ACTIONS=true
run
check "where a job has them, the whole gate passes" [ "$rc" = 0 ]
check "and says who runs them" has "$out" "skip  the $left, where there is none: the job hops of this workflow runs them all"
run --alpha
check "an alpha's gate leaves them to the job too" [ "$rc" = 0 ]
check "and the hops, which it says" has "$out" "skip  the hops from the released versions: the job hops"
unset INDUSTRY_HOPS_JOB
run --alpha
check "with no job named, an alpha's gate fails without a sandbox" [ "$rc" = 1 ]
unset GITHUB_ACTIONS
rm "$T/on.no-sandbox-tests"
run --changed
check "a light check that passed over none says nothing of it" lacks "$out" "$left"
touch "$T/on.hop"
run --changed
check "a failure stays one, whatever else was left out" [ "$rc" = 1 ]
check "and is told as one" has "$out" "FAIL  $hops"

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

# The hops from 2.1, 2.2 and 2.3 start this tree's industry and industry-interface,
# which xtask is not built from, and those from 2.2 and 2.3 its industry-millwright.
fresh
echo "filter rdeps(=interface)" >"$T/selection"
printf '%s\n' serde >"$T/deps"
printf '%s\n' interface >"$T/deps.interface"
run --changed
check "a change of the Interface's program alone runs all three" has "$calls" "-- hop 2.1 2.2 2.3"
fresh
echo "filter rdeps(=industry-host)" >"$T/selection"
printf '%s\n' xtask workshop >"$T/deps"
printf '%s\n' industry industry-host >"$T/deps.industry"
run --changed
check "a change of the industry program alone runs the hops from 2.1, 2.2 and 2.3" has "$calls" "-- hop 2.1 2.2 2.3"
check "and not the one from 2.0, which starts no program of the tree" lacks "$calls" "-- hop 2.0"
printf '%s\n' industry >"$T/deps.industry"
run --changed
check "a change that reaches neither runs no hop" lacks "$calls" "-- hop"
printf '%s\n' millwright industry-host >"$T/deps.millwright"
run --changed
check "a change of the millwright program alone runs the hops from 2.2 and 2.3" has "$calls" "-- hop 2.2 2.3"
check "and no other" lacks "$calls" "-- hop 2.1"
rm "$T/deps.millwright"
printf '%s\n' xtask industry-host >"$T/deps"
run --changed
check "a change that reaches xtask alone runs the hop from 2.0" has "$calls" "-- hop 2.0"
check "and those from 2.1, 2.2 and 2.3" has "$calls" "-- hop 2.1 2.2 2.3"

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
{
  for n in $(seq 100); do echo "        PASS [   0.0${n}s] ($n/101) workshop::it ticket_page::passed_$n"; done
  echo '        FAIL [   0.100s] (101/101) workshop::it obeya_routes::a_press'
} >"$T/before"
echo '        FAIL [   0.100s] (101/101) workshop::it obeya_routes::a_press' >"$T/reds"
run
check "the run's file holds the time of every test" has "$(grep '^nextest run' <<<"$calls")" "--status-level pass --final-status-level fail"
check "a red run prints the failed test first" [ "$(grep -A1 '^FAIL  tests' <<<"$out" | tail -n 1 | awk '{print $NF}')" = obeya_routes::a_press ]
check "and none of those that passed" lacks "$out" "ticket_page::passed_"
sed 's/^/ /' "$T/before" >>"$T/reds"
run --changed
check "nor in the light check, whose run repeats them after its summary" lacks "$out" "ticket_page::passed_"
check "which names the failed one" has "$out" "obeya_routes::a_press"
rm -f "$T/reds"
run
check "a green run prints no test" lacks "$out" "ticket_page::passed_"

# A run that ends before its summary: the failed test stands among many that
# passed, and what comes last is nextest's own word, or nothing.
for last in '  Cancelling due to interrupt: 3 tests still running' ''; do
  fresh
  touch "$T/on.no-summary"
  {
    echo '        FAIL [   0.100s] (  1/101) workshop::it obeya_routes::a_press'
    for n in $(seq 100); do
      echo "        PASS [   0.0${n}s] ($n/101) workshop::it ticket_page::passed_$n"
      echo "        SLOW [> 60.000s] (───────) workshop::it ticket_page::slow_$n"
      echo "        LEAK [   0.100s] ($n/101) workshop::it ticket_page::leaked_$n"
    done
    [ -z "$last" ] || echo "$last"
  } >"$T/before"
  run
  check "a run that ends before its summary fails" [ "$rc" = 1 ]
  check "and names the test that failed" has "$out" "obeya_routes::a_press"
  check "and none that passed" lacks "$out" "ticket_page::"
done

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
check "and says so" has "$out" "skip  the hops (an alpha's gate: a job of the release runs them)"
check "the millwright cases still run" has "$calls" "ran skills/millwright/scripts/test.sh"

# The red list of the alpha stage (.tehas/riphub-red.list): while it stands,
# a tests step red only on listed tests is green with a note; anything else
# fails as before.
fresh
printf '%s\n' \
  '     FAIL [   0.100s] (1/3) workshop::it obeya_routes::a_press' \
  '     FAIL [   0.200s] (2/3) workshop::it ticket_page::a_reply' >"$T/reds"
mklist '# a comment' 'crates/workshop obeya_routes::a_press' 'crates/workshop ticket_page::a_reply'
run
check "a run red only on listed tests ends green" [ "$rc" = 0 ]
check "and prints the ok line of a green step" has "$out" "ok    tests (cargo nextest)"
check "and a note of how many stood on the list" has "$out" "note  2 red tests stood on the red list"
check "naming each" has "$out" "workshop obeya_routes::a_press, workshop ticket_page::a_reply"

fresh
printf '%s\n' \
  '     FAIL [   0.100s] (1/2) workshop::it obeya_routes::a_press' >"$T/reds"
mklist 'crates/workshop obeya_routes::a_press'
run --changed
check "the same red on the light check is green too" [ "$rc" = 0 ]
check "with the note" has "$out" "red tests stood on the red list"
check "and the light check runs every test while a list stands" has "$(grep '^nextest run' <<<"$calls")" "--no-fail-fast"

fresh
printf '%s\n' \
  '     FAIL [   0.100s] (1/2) workshop::it obeya_routes::a_press' >"$T/reds"
mklist 'crates/workshop ticket_page::a_reply'
run
check "a failure off the list fails the step" [ "$rc" = 1 ]
check "naming the failed test as today" has "$out" "obeya_routes::a_press"
check "and printing no note" lacks "$out" "red tests stood on the red list"

fresh
printf '%s\n' \
  '     FAIL [   0.100s] (1/3) workshop::it obeya_routes::a_press' \
  '     FAIL [   0.200s] (2/3) workshop::it obeya_routes::a_filing' >"$T/reds"
mklist 'crates/workshop obeya_routes::a_press'
run
check "a mix of listed and unlisted failures fails" [ "$rc" = 1 ]
check "naming them" has "$out" "obeya_routes::a_filing"
check "and printing no note" lacks "$out" "red tests stood on the red list"
check "telling the unlisted one alone apart" has "$out" "note  not on the red list, 1: workshop obeya_routes::a_filing"

fresh
printf '%s\n' \
  '     FAIL [   0.100s] (1/2) workshop::it obeya_routes::a_press' >"$T/reds"
run
check "without the list a red test fails as today" [ "$rc" = 1 ]
check "naming the failed test" has "$out" "obeya_routes::a_press"

fresh
printf '%s\n' \
  '     FAIL [   0.100s] (1/2) workshop::it obeya_routes::a_press' >"$T/reds"
mklist '# only a comment, so the list stands empty'
run
check "an empty list tolerates nothing" [ "$rc" = 1 ]
check "naming the failed test" has "$out" "obeya_routes::a_press"

fresh
printf '%s\n' \
  '     Running tests/it/main.rs (/cache/target/debug/build/workshop/deadbeefcafe1234/out/it-deadbeefcafe1234)' \
  'test obeya_routes::a_press ... FAILED' \
  'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s' >"$T/redtest"
touch "$T/on.no-nextest"
mklist 'crates/workshop obeya_routes::a_press'
run
check "without nextest the cargo test fallback reads the list too" [ "$rc" = 0 ]
check "with the note" has "$out" "1 red tests stood on the red list"

fresh
run --all
check "an unknown word is a usage error" [ "$rc" = 2 ]
run --alpha --changed
check "two words are a usage error" [ "$rc" = 2 ]

echo "verify_test.sh: $cases cases, $failures failed"
[ "$failures" = 0 ]
