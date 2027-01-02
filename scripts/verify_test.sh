#!/usr/bin/env bash
# The gate's own cases: scripts/verify.sh run in a scratch copy whose steps
# and cargo are stubs. It checks the order, the stop of --changed at the
# first failure, the selection the tests run, what stands in for a
# missing nextest, what the red list of the alpha stage tolerates, and the
# architecture test against its base, at the end with the real script.
# Run by scripts/verify.sh; needs bash, git and python3.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
T=$(mktemp -d) || exit 1
trap 'rm -rf "$T"' EXIT
export T
# The base, and the time the architecture test is given, are the caller's
# words for its own tree; the scratch tree has neither its branches nor its
# standard, so the cases set them where they mean to and the rest go without.
unset INDUSTRY_VERIFY_BASE INDUSTRY_VERIFY_ARCH_SECONDS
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
# The architecture test's stub says what it was asked. The tree is a git
# repository with two commits: origin/main at the first, HEAD at the second.
printf '%s\n' 'import os, sys' 'open(os.environ["T"] + "/calls", "a").write("architecture " + " ".join(sys.argv[1:]) + "\n")' \
  'if os.path.exists(os.environ["T"] + "/arch-says"): print(open(os.environ["T"] + "/arch-says").read(), end="")' \
  'if not os.path.exists(os.environ["T"] + "/arch-quiet"): print("## Architecture test")' >"$tree/scripts/architecture.py"
g() { git -C "$tree" -c user.name=t -c user.email=t@example.invalid "$@"; }
g init -q && g add -A && g commit -q -m one && g update-ref refs/remotes/origin/main HEAD &&
  g commit -q --allow-empty -m two || exit 1
first=$(g rev-parse HEAD~1) second=$(g rev-parse HEAD)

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

# The architecture test runs in every mode, against the merge base with the
# base: INDUSTRY_VERIFY_BASE, else origin/HEAD where it is set, else origin/main.
fresh
for m in "" --changed --alpha; do
  run $m
  check "the architecture test runs${m:+ in $m}, against the merge base with origin/main" has "$calls" "architecture --base $first"
done
check "and before the format" [ "$(grep -n '^architecture' <<<"$calls" | cut -d: -f1)" -lt "$(grep -n '^fmt' <<<"$calls" | cut -d: -f1)" ]
g update-ref refs/remotes/origin/v2.4 HEAD && g symbolic-ref refs/remotes/origin/HEAD refs/remotes/origin/v2.4
run --changed
check "origin/HEAD, where it is set, is the base" has "$calls" "architecture --base $second"
check "of the selection too" has "$calls" "-- changed origin/HEAD"
INDUSTRY_VERIFY_BASE=origin/main run --changed
check "INDUSTRY_VERIFY_BASE comes first" has "$calls" "architecture --base $first"
g symbolic-ref -d refs/remotes/origin/HEAD
# A standard out of reach, where the cached one stood in: a pass, and the
# script's warning under it, in every mode.
printf '%s\n' 'architecture: std5 resolved to 2026-12-30 (0123456789ab)' \
  'Warning: https://standard.example.invalid/tehas-standard could not be reached; the checks ran at the last resolution of std5, cached at /c.' >"$T/arch-says"
for m in "" --changed --alpha; do
  run $m
  check "a cached standard passes${m:+ in $m}" has "$out" "ok    the architecture test of the standard (scripts/architecture.py)"
  check "and says so under the step${m:+ in $m}" has "$out" "note  Warning: https://standard.example.invalid/tehas-standard could not be reached; the checks ran at the last resolution"
done
check "the whole gate still passes then" [ "$rc" = 0 ]
rm "$T/arch-says"
run
check "a standard that was reached adds no note" lacks "$out" "note  Warning:"

# The script's own heading, which it prints on every run that ends 0, is
# the proof that the check ran: a script that prints none fails the step.
touch "$T/arch-quiet"
for m in "" --changed --alpha; do
  run $m
  check "a script that prints no heading fails${m:+ in $m}" has "$out" "FAIL  the architecture test of the standard (scripts/architecture.py)"
  check "and says why${m:+ in $m}" has "$out" "printed no line '## Architecture test'"
done
# The heading is a whole line of its own: a line that only holds the words,
# or holds them and more, is no heading.
for h in 'Architecture' '## Architecture' '## Architecture test, almost' ' ## Architecture test' '### Architecture test'; do
  printf '%s\n' "$h" >"$T/arch-says"
  run --changed
  check "a script that prints '$h' and no heading fails" has "$out" "FAIL  the architecture test of the standard (scripts/architecture.py)"
  check "and says why ('$h')" has "$out" "printed no line '## Architecture test'"
done
rm "$T/arch-quiet" "$T/arch-says"
# The time limit is a whole number of seconds from 1 to 99999. Anything else
# fails the step before the script runs: timeout takes 0 and infinity as no
# limit at all, and --help or --version as its own word, which ends 0
# unlooked; a limit set but empty is not the 120 of an unset one.
for s in --help --version 0 infinity 1.5 -1 012 "2 3" 5s "" 100000 999999; do
  INDUSTRY_VERIFY_ARCH_SECONDS=$s run --changed
  check "a time limit of '$s' fails the step" has "$out" "FAIL  the architecture test of the standard (scripts/architecture.py)"
  check "and says why ('$s')" has "$out" "INDUSTRY_VERIFY_ARCH_SECONDS is '$s', not a whole number of seconds from 1 to 99999"
  check "and the script never ran ('$s')" lacks "$calls" "architecture --base"
done
# Its digits are ASCII ones in every locale: under en_US.UTF-8 a range such
# as [0-9] also takes other scripts' digits, which timeout cannot read.
if grep -qix 'en_US.utf-\?8' <<<"$(locale -a 2>/dev/null)"; then
  for s in '1٣' '１' '1５'; do
    LC_ALL=en_US.UTF-8 INDUSTRY_VERIFY_ARCH_SECONDS=$s run --changed
    check "a time limit of '$s' fails the step under en_US.UTF-8" has "$out" "FAIL  the architecture test of the standard (scripts/architecture.py)"
    check "and says why ('$s')" has "$out" "INDUSTRY_VERIFY_ARCH_SECONDS is '$s', not a whole number of seconds from 1 to 99999"
    check "and the script never ran ('$s')" lacks "$calls" "architecture --base"
  done
else
  echo "note: no en_US.UTF-8 locale here, so the limit's digits are not tried under it"
fi
for s in 7 99999; do
  INDUSTRY_VERIFY_ARCH_SECONDS=$s run --changed
  check "a time limit of $s seconds passes" has "$out" "ok    the architecture test of the standard (scripts/architecture.py)"
done

# The real script, over a standard of one check, R1's /api/ at 0: at v2 it
# fetches nothing.
tree=$T/arch
cp -a "$T/tree" "$tree" && cp "$root/scripts/architecture.py" "$tree/scripts/" && mkdir -p "$tree/src" || exit 1
printf '%s\n' '[standard]' 'url = "https://github.com/tehas-app/tehas-standard"' 'version = "v2"' >"$tree/tehas.toml"
printf '%s\n' 'version = 1' '[[check]]' 'id = "routes"' 'rule = "R1"' 'what = "no route"' "pattern = '/api/'" 'files = ["src/**"]' 'max = 0' >"$tree/architecture.toml"
echo 'fn a() {}' >"$tree/src/a.rs"
g add -A && g commit -q -m standard && g update-ref refs/remotes/origin/main HEAD || exit 1
arch="the architecture test of the standard (scripts/architecture.py)"
both() { # rc words...: the whole gate and the light check
  local want=$1 m
  shift
  for m in "" --changed; do
    fresh
    run $m
    check "$what${m:+ ($m)}" [ "$rc" = "$want" ]
    for w in "$@"; do check "$what${m:+ ($m)}: $w" has "$out" "$w"; done
  done
}
echo note >"$tree/notes.md"
what="a clean change passes the architecture test" both 0 "ok    $arch"
echo 'call("/api/x")' >"$tree/src/b.rs"
what="a planted breach, untracked yet, fails it" both 1 "FAIL  $arch" "routes (R1): 1 places, 0 allowed"
rm "$tree/src/b.rs"
export INDUSTRY_VERIFY_BASE=origin/gone
what="a base that is not here fails it, never passes it" both 1 "FAIL  $arch" "no merge base of HEAD with origin/gone here"
unset INDUSTRY_VERIFY_BASE
g update-ref -d refs/remotes/origin/main
what="so does a clone without origin/HEAD and origin/main" both 1 "FAIL  $arch" "no merge base of HEAD with origin/main here"
g update-ref refs/remotes/origin/main HEAD
sed -i 's/"v2"/"std5"/' "$tree/tehas.toml"
export XDG_CACHE_HOME=$T/cache TEHAS_STANDARD_FROM=$T/no-standard
what="a standard neither fetched nor cached fails it" both 1 "FAIL  $arch" "cannot read the line's head"
# A standard whose fetch hangs: the step stops the script at its time and
# fails, and says why. git runs the ext transport's command as the
# remote, so `sleep` stands in for a server that never answers.
export TEHAS_STANDARD_FROM="ext::sleep 60" GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=protocol.ext.allow GIT_CONFIG_VALUE_0=always
export INDUSTRY_VERIFY_ARCH_SECONDS=2
started=$SECONDS
what="a fetch of the standard that hangs fails it" both 1 "FAIL  $arch" "did not end within 2 s and was stopped"
check "and the hang is cut at its time, not waited out" [ $((SECONDS - started)) -lt 40 ]
unset XDG_CACHE_HOME TEHAS_STANDARD_FROM GIT_CONFIG_COUNT GIT_CONFIG_KEY_0 GIT_CONFIG_VALUE_0 INDUSTRY_VERIFY_ARCH_SECONDS
sed -i 's/"std5"/"v2"/' "$tree/tehas.toml"
rm "$tree/scripts/architecture.py"
what="a tree without the script fails it" both 1 "FAIL  $arch" "can't open file"
: >"$tree/scripts/architecture.py"
what="an emptied script fails it" both 1 "FAIL  $arch" "printed no line '## Architecture test'"
rm "$tree/tehas.toml" && cp "$root/scripts/architecture.py" "$tree/scripts/" && g add -A && g commit -q -m none &&
  g update-ref refs/remotes/origin/main HEAD
what="a tree that names no standard passes over it, and says so" both 0 "skip  $arch" "SKIPPED the architecture test: this tree names no standard"

echo "verify_test.sh: $cases cases, $failures failed"
[ "$failures" = 0 ]
