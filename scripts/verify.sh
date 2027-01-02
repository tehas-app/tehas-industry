#!/usr/bin/env bash
# The gate of this repository: what must pass before a change is proposed.
#
#   scripts/verify.sh    the name lint (scripts/check-generic.sh), the
#                        architecture test of the standard
#                        (scripts/architecture.py --base, below), the format
#                        (rustfmt), the lints (clippy, every warning an
#                        error), the public item checks
#                        (scripts/architecture_checks_test.py), the RipHub
#                        counter's cases (scripts/riphub_count_test.py), the
#                        lean roster's cases
#                        (scripts/lean_roster_test.py), the changelog
#                        collector's cases
#                        (scripts/collect_changelog_test.py), the gate's own
#                        cases (scripts/verify_test.sh), every
#                        test of the workspace, the
#                        millwright scripts' cases
#                        (skills/millwright/scripts/test.sh) and the
#                        signed v2.0.0 release on the settings of
#                        deploy/README.md, "Obeya from 2.0", and
#                        this tree after the signed v2.1.0 release and
#                        after the signed v2.2.3 and v2.3.6 ones, with a
#                        way back to each, on their settings, secrets and state
#                        (cargo xtask hop)
#   scripts/verify.sh --changed
#                        the light check of a pull request: the steps up
#                        to the tests, then the tests of the packages the
#                        change since the merge base with the base (below)
#                        touches and of every package that depends on one
#                        (cargo xtask changed), and always xtask's, whose
#                        checks scan the whole tree. The millwright scripts'
#                        cases and the hops run when the change reaches a
#                        package they run (millwright; xtask, for the
#                        hops from 2.1, 2.2 and 2.3 industry too, and for the
#                        ones from 2.2 and 2.3 millwright) through its normal
#                        dependencies. A change outside crates/ and
#                        docs/ tests everything. It stops at the first step
#                        that fails and names on a "note" line what it left
#                        out.
#   scripts/verify.sh --alpha
#                        the gate of an alpha's release: the whole gate
#                        without the hops, which a job of the release runs
#                        for every tag.
#
# The base is INDUSTRY_VERIFY_BASE, else origin/HEAD where it is set (a
# cycle's clone points it at the branch the work goes into), else
# origin/main. Every mode runs the architecture test with --base the merge
# base of HEAD with it, over the files git would commit now, untracked ones
# included, through a copy of the index. No merge base fails that step, and
# so does a standard the script can neither fetch nor find in its cache
# (~/.cache/tehas-standard), or one that does not end within
# INDUSTRY_VERIFY_ARCH_SECONDS (120 when unset): a check that could not look
# never passes. That limit must be a whole number of seconds from 1 to 99999,
# in ASCII digits, and set but empty is no limit; the script's output must
# hold its own heading, '## Architecture test', as a whole line: else the
# step fails, so an emptied script or a limit such as --help, 0 or infinity
# never reads ok. A cached standard that stood in for one out of reach passes,
# with the script's warning as a note under the step.
#
# The steps run by cost, the cheapest first. The tests run under cargo
# nextest, every test of every program in one pool; where nextest is not
# installed cargo test runs them, one program after the other, and a "note"
# line says so, except under CI, where that fails. Needs cargo with rustfmt
# and clippy, git and python3. Any other missing tool is a failure, not a
# skip, but for bwrap in the light check: without it the hops from 2.1, 2.2 and
# 2.3 are skipped there, and the line says so. The whole gate fails without it,
# but where its workflow gives the hops to a job of their own and names it in
# INDUSTRY_HOPS_JOB: then it names that job in their place. So it is with the tests
# that need a sandbox (cargo xtask sandboxed): without bwrap they fail in the whole
# gate, are left to that job where one is named, and are passed over in the light
# check, which says how many. Cargo fetches the crates the first time it builds,
# and the hop steps
# download the v2.0.0, v2.1.0, v2.2.3 and v2.3.6 releases the first time they run,
# keeping them in ~/.cache/tehas-industry-hop by tag: without the network and with
# nothing kept, a step fails and says why. Prints one line per step, "ok" for one
# that ran whole, "skip" for one that did not, and under it what it left out.
#
# Exit: 0 everything that ran passed, 1 a step failed.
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
# The whole gate leaves the hops, and the tests that need a sandbox, to another
# job where its workflow names one.
# Only there: anywhere else they run here, or fail. The gate's own cases do not
# inherit the name.
hops_job=
if [ "$changed" = 0 ] && [ "${GITHUB_ACTIONS:-}" = true ]; then hops_job=${INDUSTRY_HOPS_JOB:-}; fi
unset INDUSTRY_HOPS_JOB

# The red list of the alpha stage (tehas-app/tehas-industry#2989): while this
# file stands, a tests step whose every failure is a test it names ends green
# with a note. A line is the package directory, one space, the test path as
# the test runner prints it; a line beginning with the number sign is a
# comment. A line goes in only with its reason and comes out with its cure,
# and the list stands empty from the first beta on. Without the file the step
# behaves as ever.
red_list=.tehas/riphub-red.list

# Whether the step still runs: in a run that stops, a step after a failure
# is only named as left out.
runs() { # name
  if [ "$changed" = 1 ] && [ "$failed" = 1 ]; then
    left+=("$1")
    return 1
  fi
}

report() { # name status output
  # A step says SKIPPED of what it could not run here. That is no pass.
  local skipped
  skipped=$(grep '^SKIPPED ' <<<"$3")
  if [ "$2" = 0 ] && [ -n "$skipped" ]; then
    echo "skip  $1"
    sed 's/^/      /' <<<"$skipped"
  elif [ "$2" = 0 ]; then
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
# When the red list of the alpha stage stands and every failure of the run is
# a test it names, the step is green with a note; anything else, and every
# run of a tree without the file, fails as before.
test_step() { # name [filterset]
  local out rc=0 reds bad=
  runs "$1" || return 0
  out=$(tests "${2:-}" 2>&1) || rc=$?
  sandboxed
  # A run cut short by a signal leaves tests unrun: nothing is tolerated
  # then, as the nextest warning names them.
  if [ "$rc" != 0 ] && [ -f "$red_list" ] && ! grep -q 'not run due to' "$tmp/tests"; then
    reds=$tmp/red-failures
    failures_of "$tmp/tests" >"$reds"
    bad=$(awk '
      NR == FNR {
        if ($0 ~ /^[ ]*#/ || NF != 2) next
        d = $1; sub(/^.*\//, "", d)
        ok[d "\036" $2] = 1
        next
      }
      NF == 2 && !(($1 "\036" $2) in ok) { print }
    ' "$red_list" "$reds")
    if [ -s "$reds" ] && [ -z "$bad" ]; then
      echo "ok    $1"
      echo "note  $(wc -l <"$reds" | tr -d ' ') red tests stood on the red list: $(paste -sd ',' "$reds" | sed 's/,/, /g')"
      return 0
    fi
  fi
  report "$1" "$rc" "$out"
  # The step prints the first failures alone, so the ones the list does not
  # name are told apart here: they are what stops the run.
  [ -z "$bad" ] ||
    echo "note  not on the red list, $(printf '%s\n' "$bad" | wc -l | tr -d ' '): $(printf '%s\n' "$bad" | head -n 40 | paste -sd ',' - | sed 's/,/, /g')"
}

# What became of the tests that need a sandbox, when not all of them had to run.
sandboxed() {
  local over
  if [ -n "$hops_job" ]; then
    echo "skip  the tests that need a sandbox, where there is none: the job $hops_job of this workflow runs them all, and is red where it cannot"
  elif over=$(grep -cE '^ *\*\*\* SKIPPED' "$tmp/tests"); then
    echo "skip  $over tests that need a sandbox, which this machine does not give: they passed themselves over"
  fi
}

# The tests: nextest where it is installed, over the filterset in $1 when
# one is given. A run of no test fails: the selection names packages that
# hold tests, and the whole workspace holds many.
# The run's file lists every test with its time, for who reads it while the
# run lasts: it goes with $tmp.
tests() { # [filterset]
  local out=$tmp/tests rc=0 keep_on=(--no-fail-fast)
  # The light check stops at the first failed test while no red list of the
  # alpha stage stands; the whole gate, and every run the red list must
  # read, runs them all, so that one run names every fault: a run cut short
  # would hide the failures the reader has to weigh.
  [ "$changed" = 0 ] || [ -f "$red_list" ] || keep_on=()
  # A test that needs a sandbox and finds none fails here in the whole gate, and
  # no caller lets it off, unless a job of the workflow has them. The light check
  # keeps the words of the tests that passed, which say that they did not run.
  local need=() words=()
  if [ "$changed" = 1 ]; then
    words=(--success-output final)
  elif [ -z "$hops_job" ]; then
    need=(env MW_REQUIRE_SANDBOX=1)
  fi
  if cargo nextest --version >/dev/null 2>&1; then
    "${need[@]}" cargo nextest run --workspace --all-targets --locked --cargo-quiet \
      --show-progress none --status-level pass --final-status-level fail \
      --failure-output final --no-tests fail "${words[@]}" "${keep_on[@]}" ${1:+-E "$1"} >"$out" 2>&1 || rc=$?
    grep -q '^ *Summary \[' "$out" || [ "$rc" != 0 ] || rc=1
  else
    "${need[@]}" cargo test --workspace --all-targets --locked "${keep_on[@]}" >"$out" 2>&1 || rc=$?
  fi
  # The names of what failed first, then the run's own last lines: the step
  # prints forty lines of what it is given.
  if [ "$rc" != 0 ]; then
    sed -n '/^ *Summary \[/,$p' "$out" | grep -E '^ +[A-Z]+[A-Z0-9 -]* \[ *[0-9.]+s\] ' | grep -vE '^ +(PASS|LEAK|Summary) ' | head -n 20
    grep -E '^test .* FAILED$' "$out" | head -n 20
    # Without the tests that passed: a run that ends before its summary has
    # its failures among them.
    grep -vE '^ +(PASS|SLOW|LEAK) +\[' "$out" | tail -n 20
  fi
  return "$rc"
}

# The failures of a red run, one "<package> <test path>" line each, sorted and
# deduplicated: nextest prints a FAIL line per failure with the package double
# colon its target and the test path, and the cargo test fallback prints test
# lines that end with FAILED, the package given by the preceding Running line.
# $1 is the log the run wrote.
failures_of() { # run-log
  if grep -q '^ *Summary \[' "$1"; then
    grep -E '^ +FAIL' "$1" |
      sed -E 's/^ +FAIL[A-Z0-9 -]* \[ *[0-9.]+s\] +//; s/^\([0-9]+\/[0-9]+\) //' |
      awk 'NF == 2 { split($1, a, "::"); print a[1] " " $2 }'
  else
    awk '
      /^ +Running / {
        pkg = ""
        p = $NF
        gsub(/^\(|\)$/, "", p)
        n = split(p, seg, "/")
        bin = seg[n]
        sub(/-[0-9a-f]{6,}$/, "", bin)
        for (i = 1; i < n; i++) if (seg[i] == "build") pkg = seg[i + 1]
        if (pkg == "") pkg = bin
        next
      }
      $1 == "test" && $NF == "FAILED" && NF >= 4 { print pkg " " $2 }
    ' "$1"
  fi | sort -u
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

# The architecture test, by the standard's own script, on the files git
# would commit now: a copy of the index with every change added, so an
# untracked file counts and the checkout's index is untouched. It runs in
# every mode; a run that could not look, without a merge base, a script or
# the standard, fails. The script fetches the standard with no time limit of
# its own, so the step gives it INDUSTRY_VERIFY_ARCH_SECONDS (120 when unset),
# which must be a whole number of seconds from 1 to 99999 (its digits ASCII
# in every locale, so a class lists them rather than a range), and then stops
# it: a fetch that hangs ends red, and says so, never green. A limit set but
# empty is no number, never the 120 of an unset one. The script prints its
# own heading, a whole line, on every run that ends 0; an exit 0 without it
# (an emptied script, or a word timeout took as its own) is no pass.
# A standard it could not reach, where a cached one stood in, is still a
# pass, and its warning is printed under the step as a note. The gate keeps
# no pass from one run to the next, so a cached standard's pass is never kept.
architecture_step() { # name
  local out rc=1 idx=$tmp/architecture-index secs=${INDUSTRY_VERIFY_ARCH_SECONDS-120}
  runs "$1" || return 0
  if ! [[ $secs =~ ^[123456789][0123456789]{0,4}$ ]]; then
    out="INDUSTRY_VERIFY_ARCH_SECONDS is '$secs', not a whole number of seconds from 1 to 99999, so the architecture test was not run"
  elif [ -z "$merge_base" ]; then
    out="no merge base of HEAD with $base here: fetch it, or name a base that is here in INDUSTRY_VERIFY_BASE"
  elif ! cp -p "$(git rev-parse --git-path index)" "$idx" 2>/dev/null || ! GIT_INDEX_FILE=$idx git add -A 2>/dev/null; then
    out="git could not copy the index and add the changes to it, so there is nothing to check"
  else
    rc=0
    out=$(GIT_INDEX_FILE=$idx timeout -k 5 "$secs" python3 -I scripts/architecture.py --base "$merge_base" 2>&1) || rc=$?
    if [ "$rc" = 124 ] || [ "$rc" = 137 ]; then
      out+=$'\n'"the architecture test did not end within $secs s and was stopped: the fetch of the standard may hang; a check that could not look never passes"
    fi
    if [ "$rc" = 0 ] && ! grep -qx '## Architecture test' <<<"$out"; then
      rc=1
      out+=$'\n'"scripts/architecture.py ended 0 but printed no line '## Architecture test', its own heading, so it did not check this tree"
    fi
    # The script's word for a repository that names no standard: no pass.
    if [ "$rc" = 0 ] && grep -q '^Skipped: ' <<<"$out"; then
      out+=$'\nSKIPPED the architecture test: this tree names no standard that is enforced'
    fi
  fi
  report "$1" "$rc" "$out"
  [ "$rc" != 0 ] || grep '^Warning: ' <<<"$out" | sed 's/^/note  /'
  return 0
}

tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT

base=${INDUSTRY_VERIFY_BASE:-}
if [ -z "$base" ]; then
  base=origin/main
  git rev-parse -q --verify refs/remotes/origin/HEAD >/dev/null 2>&1 && base=origin/HEAD
fi
merge_base=$(git merge-base HEAD "$base" 2>/dev/null)

if ! cargo nextest --version >/dev/null 2>&1; then
  if [ -n "${CI:-}" ]; then
    echo "FAIL  the test runner (cargo nextest is not installed)"
    failed=1
  else
    echo "note  cargo nextest is not installed: cargo test runs the test programs one after the other"
  fi
fi

step "names and addresses (scripts/check-generic.sh)" scripts/check-generic.sh
architecture_step "the architecture test of the standard (scripts/architecture.py)"
step "format (cargo fmt --check)" cargo fmt --all --check
step "lints (cargo clippy -D warnings)" \
  cargo clippy --workspace --all-targets --locked -- -D warnings
step "the public item checks (scripts/architecture_checks_test.py)" \
  python3 -I scripts/architecture_checks_test.py
step "the RipHub counter's cases (scripts/riphub_count_test.py)" \
  python3 -I scripts/riphub_count_test.py
step "the lean roster's cases (scripts/lean_roster_test.py)" \
  python3 -I scripts/lean_roster_test.py
step "the changelog collector's cases (scripts/collect_changelog_test.py)" \
  python3 -I scripts/collect_changelog_test.py
step "the gate's own cases (scripts/verify_test.sh)" scripts/verify_test.sh
# The selection of the change builds xtask, so it comes after the cheap
# checks, and not at all once one of them has failed.
selection=all
if [ "$changed" = 1 ] && [ "$failed" = 0 ]; then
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
# The page models' property tests are not here: the Interface's own gate runs
# them at their larger numbers on every run from v2.3.0-alpha.5 on, and
# industry takes it by tag only (tehas-app/tehas-interface#22).
# After the tests, whose build gives it industry-millwright. It goes when the
# scripts' cases are all in Rust (#850).
target=$(realpath -m "${CARGO_TARGET_DIR:-target}")
if reaches millwright; then
  step "millwright scripts (skills/millwright/scripts/test.sh)" \
    env INDUSTRY_MILLWRIGHT="$target/debug/industry-millwright" \
    skills/millwright/scripts/test.sh
fi
if [ -n "$hops_job" ]; then
  echo "skip  the hops from the released versions: the job $hops_job of this workflow runs them all, and is red where it cannot"
elif [ "$alpha" = 1 ]; then
  echo "skip  the hops (an alpha's gate: a job of the release runs them)"
else
  # A host on 2.0 follows the guide with 2.0's program: it must read each
  # state before the upgrade and refuse the one in 2.1's names (#2335). It
  # starts no program of this tree but xtask.
  if reaches xtask; then
    step "the 2.0 release on the guide from 2.0 (cargo xtask hop)" \
      cargo run -q -p xtask --locked -- hop 2.0
  fi
  # What 2.1, 2.2 and 2.3 wrote on a host, this tree goes on from
  # (tehas-app/tehas-industry#3199), side by side in one run. All three start
  # this tree's industry, which xtask is not built from, and its
  # industry-workshop, which is of a package xtask is built from, and its
  # industry-interface. Those from 2.2 and 2.3 start its industry-millwright too.
  hops=()
  if reaches xtask || reaches industry || reaches interface; then
    hops=(2.1 2.2 2.3)
  elif reaches millwright; then
    hops=(2.2 2.3)
  fi
  if [ "${#hops[@]}" -gt 0 ]; then
    # The gate of a beta, a candidate and a final leaves nothing out.
    need=()
    [ "$changed" = 1 ] || need=(env MW_REQUIRE_SANDBOX=1)
    step "this tree on the settings and the state of ${hops[*]} (cargo xtask hop)" \
      "${need[@]}" cargo run -q -p xtask --locked -- hop "${hops[@]}"
  fi
fi
if [ "${#left[@]}" -gt 0 ]; then
  printf -v why '%s; ' "${left[@]}"
  echo "note  stopped at the first failure, not run: ${why%; }"
fi

exit "$failed"
