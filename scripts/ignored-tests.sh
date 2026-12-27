#!/usr/bin/env bash
# The tests marked #[ignore] that need neither the network, nor root, nor a
# host: the lines `run` of scripts/ignored-tests.tsv. No other run takes them,
# since they take minutes. The other half of that list is by hand and never
# runs here.
#
#   scripts/ignored-tests.sh    build the workspace's tests, run those of the
#                               list and print each with its time
#
# It fails when a test fails, when one of the list has not run and passed, and
# when the build holds an ignored test that is not in the list. Needs cargo
# with nextest.
#
# Exit: 0 every one ran and passed, 1 not, 2 bad usage.
set -uo pipefail
# One order for sort and comm, whatever the machine speaks.
export LC_ALL=C

[ "$#" = 0 ] || {
  echo "usage: scripts/ignored-tests.sh" >&2
  exit 2
}
cd "$(dirname "$0")/.." || exit 1
list=scripts/ignored-tests.tsv
build=(--workspace --all-targets --locked --cargo-quiet --color never --run-ignored only)
tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT

# A test as the list names it: its package and its path.
awk -F'\t' '$1 == "run" { print $2 }' "$list" | sort >"$tmp/run"
awk -F'\t' '!/^#/ && NF { print $2 }' "$list" | sort >"$tmp/listed"
[ -s "$tmp/run" ] || {
  echo "FAIL  $list names no test to run"
  exit 1
}

cargo nextest list "${build[@]}" --message-format oneline >"$tmp/list" || {
  echo "FAIL  the ignored tests of the build cannot be listed"
  exit 1
}
sed -E 's/^([^: ]+)(::[^ ]+)? /\1 /' "$tmp/list" | sort >"$tmp/built" || {
  echo "FAIL  the listing of the build cannot be read"
  exit 1
}
unlisted=$(comm -13 "$tmp/listed" "$tmp/built") || {
  echo "FAIL  the build and the list cannot be compared"
  exit 1
}
[ -z "$unlisted" ] || {
  echo "FAIL  ignored and not in $list:"
  printf '%s\n' "$unlisted"
  exit 1
}

filter=$(sed -E 's/^([^ ]+) (.+)$/(package(=\1) \& test(=\2))/' "$tmp/run" | paste -sd '|')
cargo nextest run "${build[@]}" --show-progress none --status-level pass \
  --final-status-level fail --failure-output final --no-fail-fast \
  --no-tests fail -E "$filter" 2>&1 | tee "$tmp/out"
rc=${PIPESTATUS[0]}
# A run that says it is green has still to name each test as passed.
sed -nE 's/^ +(PASS|LEAK) +\[[^]]*\] +(\([^)]*\) +)?([^: ]+)(::[^ ]+)? ([^ ]+)$/\3 \5/p' \
  "$tmp/out" | sort >"$tmp/passed" || {
  echo "FAIL  what the run printed cannot be read"
  exit 1
}
missing=$(comm -23 "$tmp/run" "$tmp/passed") || {
  echo "FAIL  the run and the list cannot be compared"
  exit 1
}
[ -z "$missing" ] || {
  echo "FAIL  did not run and pass:"
  printf '%s\n' "$missing"
  exit 1
}
[ "$rc" = 0 ] || {
  echo "FAIL  the run ended with $rc"
  exit 1
}
echo "ok    $(wc -l <"$tmp/run" | tr -d ' ') ignored tests ran and passed"
