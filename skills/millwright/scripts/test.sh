#!/usr/bin/env bash
# Tests the parts of the millwright scripts that need no factory: settings
# loading and the memory. Uses a scratch home; touches nothing else.
#
# Usage: skills/millwright/scripts/test.sh
# Exit: 0 every case passed, 1 a case failed.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT
export HOME=$tmp MW_MEMORY=$tmp/m.db
unset MW_FACTORY MW_FACTORY_FILE
fails=0
check() { # name expected actual
  if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "FAIL  $1: expected '$2', got '$3'"; fails=1; fi
}

"$here/mw-mem" init >/dev/null 2>&1
check "no factory named exits 78" 78 $?
MW_FACTORY=nope "$here/mw-mem" init >/dev/null 2>&1
check "a missing settings file exits 78" 78 $?
mkdir -p "$tmp/.config/millwright"
printf 'MW_INDUSTRY=i1\nMW_FACTORY=f1\nMW_REPO=o/r\n' >"$tmp/.config/millwright/f1.env"
MW_FACTORY=f1 "$here/mw-mem" init >/dev/null 2>&1
check "a missing setting exits 78" 78 $?
printf 'MW_ADAPTER=nope\n' >>"$tmp/.config/millwright/f1.env"
MW_FACTORY=f1 "$here/mw-mem" init >/dev/null 2>&1
check "an unknown adapter exits 78" 78 $?
sed -i 's/MW_ADAPTER=nope/MW_ADAPTER=tehas/' "$tmp/.config/millwright/f1.env"
sed 's/f1/f2/' "$tmp/.config/millwright/f1.env" >"$tmp/.config/millwright/f2.env"
sed 's/f1/f3/; s/i1/i2/' "$tmp/.config/millwright/f1.env" >"$tmp/.config/millwright/f3.env"

export MW_FACTORY=f1
m() { "$here/mw-mem" "$@"; }
c1=$(m case add 12 cap-a "it's the host" "blocked by=9" "file:1")
check "case add prints an id, quotes and all" 1 "$c1"
m case add x cap-a c a >/dev/null 2>&1
check "a non-number issue exits 64" 64 $?
check "an open case is listed" 1 "$(m case open | grep -c ' 12 ')"
m case outcome "$c1" shipped 34 "merged"
check "an outcome closes the case" 0 "$(m case open | grep -c ' 12 ')"
m case outcome 99 shipped >/dev/null 2>&1
check "an outcome for no case fails" 1 $?
l1=$(m lesson add factory topic-f "rule f" "why f" "$c1")
l2=$(m lesson add industry topic-i "rule i" "why i")
m lesson add global topic-g "rule g" "why g" >/dev/null
m lesson seen "$l2"
out=$(m recall cap-a)
check "recall finds a lesson through its case" 1 "$(grep -c 'topic-f' <<<"$out")"
check "recall shows how the action ended" 1 "$(grep -c 'blocked by=9 | shipped | 1' <<<"$out")"
c2=$(m case add 13 cap-b:develop "c" "act-b")
m case outcome "$c2" moot
check "a bare cap recalls its cases with a step" 1 "$(m recall cap-b | grep -c 'issue 13')"
check "a bare cap does not recall a longer cap" 0 "$(m recall cap | grep -c 'issue 1[23]')"
out=$(MW_FACTORY=f2 m recall "" rule)
check "a sibling factory sees the industry lesson" 1 "$(grep -c topic-i <<<"$out")"
check "a sibling factory does not see the factory lesson" 0 "$(grep -c topic-f <<<"$out")"
out=$(MW_FACTORY=f3 m recall "" rule)
check "another industry sees only the global lesson" "topic-g" "$(grep -o 'topic-[a-z]' <<<"$out" | tr -d '\n')"
check "export lists lessons seen twice" "topic-i" "$(m export 2 | grep -o 'topic-[a-z]')"
m lesson set "$l1" retired
check "a retired lesson is not recalled" 0 "$(m recall cap-a | grep -c topic-f)"
m act 12 label "tehas:ready" && m observe eras "x"
check "act and observe write rows" 2 "$(sqlite3 "$MW_MEMORY" 'select (select count(*) from actions) + (select count(*) from observations)')"
exit "$fails"
