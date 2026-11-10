#!/usr/bin/env bash
# Tests the parts of the millwright scripts that need no factory: settings
# loading, reserved issues, traits, the memory, the industry sweep and the
# adapters' parsing, with gh, ssh and scripts/factory stubbed. The memory's
# verbs that moved to industry-millwright run the binary, built here first;
# their cases are Rust tests too (crates/millwright/tests/mem.rs). Uses a
# scratch home; touches nothing else but the build.
#
# Usage: skills/millwright/scripts/test.sh
# Exit: 0 every case passed, 1 a case failed.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT
root=$(cd "$here/../../.." && pwd)
cargo build -q --manifest-path "$root/Cargo.toml" -p millwright --bin industry-millwright || exit 1
mkdir -p "$tmp/real"
ln -s "${CARGO_TARGET_DIR:-$root/target}/debug/industry-millwright" "$tmp/real/industry-millwright"
# The stubs below hand mem to it, so mw-mem's moved verbs still run.
export PATH="$tmp/real:$PATH" MW_REAL=$tmp/real/industry-millwright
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
c9=$(m case add 14 cap-a c a)
err=$(m case outcome "$c9" shipped owner/repo#5 "note" 2>&1 >/dev/null)
check "an outcome with a pr as owner/repo#5 exits 64" 64 $?
check "its message names the pr slot as wanting an integer" 1 "$(grep -c "<pr .*> wants an integer, not 'owner/repo#5'" <<<"$err")"
m case outcome "$c9" shipped 5 "note"
check "the same outcome with pr 5 succeeds" 0 $?
l1=$(m lesson add factory topic-f "rule f" "why f" "$c1")
l2=$(m lesson add industry topic-i "rule i" "why i")
m lesson add global topic-g "rule g" "why g" >/dev/null
check "lesson seen names the lesson it counted" "seen #$l2 topic-i (now 2)" "$(m lesson seen "$l2")"
check "lesson seen takes a topic" "seen #$l2 topic-i (now 3)" "$(m lesson seen topic-i)"
m lesson seen no-such-topic >/dev/null 2>&1
check "lesson seen of no lesson fails" 1 $?
out=$(m recall cap-a)
check "recall finds a lesson through its case" 1 "$(grep -c 'topic-f' <<<"$out")"
check "recall shows how the action ended" 1 "$(grep -c 'blocked by=9 | shipped | 1' <<<"$out")"
c2=$(m case add 13 cap-b:develop "c" "act-b")
m case outcome "$c2" moot
check "a bare cap recalls its cases with a step" 1 "$(m recall cap-b | grep -c 'issue 13')"
check "a bare cap does not recall a longer cap" 0 "$(m recall cap | grep -c 'issue 1[23]')"
# Recall by issue: every case of it on this factory, the closed one too, so a
# pass sees a stop already recorded; case open would show only the pending.
c3=$(m case add 12 cap-c "again" "act-c")
out=$(m recall 12)
check "recall of an issue lists each of its cases, pending or not" "#$c3 #$c1" \
  "$(grep -o '^#[0-9]*' <<<"$out" | tr '\n' ' ' | sed 's/ $//')"
check "and no case of another issue or factory" 0 "$(MW_FACTORY=f2 m recall 12 | grep -c '^#')"
m case outcome "$c3" moot
out=$(MW_FACTORY=f2 m recall "" rule)
check "a sibling factory sees the industry lesson" 1 "$(grep -c topic-i <<<"$out")"
check "a sibling factory does not see the factory lesson" 0 "$(grep -c topic-f <<<"$out")"
out=$(MW_FACTORY=f3 m recall "" rule)
check "another industry sees only the global lesson" "topic-g" "$(grep -o 'topic-[a-z]' <<<"$out" | tr -d '\n')"
check "export lists lessons seen twice" "topic-i" "$(m export 2 | grep -o 'topic-[a-z]')"
m lesson set "$l1" retired tester "the fix merged" >/dev/null
check "a retired lesson is not recalled" 0 "$(m recall cap-a | grep -c topic-f)"

# Stale lessons, in a memory of their own so the ids and counts above and
# below stay as they are.
sm() { MW_MEMORY=$tmp/stale.db "$here/mw-mem" "$@"; }
age() { sqlite3 "$tmp/stale.db" "update lessons set last_seen = strftime('%Y-%m-%dT%H:%M:%SZ','now','-$2 days') where id = $1"; }
s_old=$(sm lesson add factory s-old "rule old" "why old")
s_young=$(sm lesson add factory s-young "rule young" "why young")
s_global=$(sm lesson add global s-global r w)
s_ind=$(sm lesson add industry s-ind r w)
s_trait=$(sm lesson add trait:lang=rust s-trait r w)
s_other=$(MW_FACTORY=f2 sm lesson add factory s-other r w)
s_gone=$(sm lesson add factory s-gone r w)
s_adopted=$(sm lesson add factory s-adopted r w)
sm lesson set "$s_gone" retired tester "the fix merged" >/dev/null
sm lesson set "$s_adopted" adopted
for id in "$s_old" "$s_global" "$s_ind" "$s_trait" "$s_other" "$s_gone" "$s_adopted"; do age "$id" 30; done
age "$s_young" 3
out=$(sm lesson stale 14)
check "lesson stale lists an old factory lesson" 1 "$(grep -c "^#$s_old | .* | s-old | rule old | why old$" <<<"$out")"
check "lesson stale leaves out a young lesson" 0 "$(grep -c s-young <<<"$out")"
check "lesson stale leaves out other scopes" 0 "$(grep -cE 's-(global|ind|trait)' <<<"$out")"
check "lesson stale leaves out another factory's lesson" 0 "$(grep -c s-other <<<"$out")"
check "lesson stale leaves out a retired lesson" 0 "$(grep -c s-gone <<<"$out")"
check "lesson stale lists an old adopted lesson" 1 "$(grep -c s-adopted <<<"$out")"
sm lesson keep "$s_old"
check "a kept lesson is not listed again until it ages" 0 "$(sm lesson stale 14 | grep -c s-old)"
sqlite3 "$tmp/stale.db" "update lessons set reviewed_at = strftime('%Y-%m-%dT%H:%M:%SZ','now','-20 days') where id = $s_old"
check "a lesson kept long ago is listed again" 1 "$(sm lesson stale 14 | grep -c s-old)"
sm lesson keep "$s_other" 2>/dev/null
check "lesson keep refuses another factory's lesson" 1 $?
sm lesson keep "$s_global" 2>/dev/null
check "lesson keep refuses a lesson of another scope" 1 $?
check "a refused lesson stays unreviewed" 0 "$(sqlite3 "$tmp/stale.db" "select count(*) from lessons where id in ($s_other, $s_global) and reviewed_at is not null")"
sm lesson stale soon 2>/dev/null
check "lesson stale takes a number of days" 64 $?
sm lesson keep soon 2>/dev/null
check "lesson keep takes a number" 64 $?
sm lesson stale >/dev/null 2>&1
check "lesson stale needs its days" 64 $?
first=""
for n in $(seq 1 22); do
  id=$(sm lesson add factory "s-many-$n" r w)
  age "$id" $((100 + n))
  first=$id
done
out=$(sm lesson stale 14)
check "lesson stale lists at most 20, oldest first" "20 $first" "$(grep -c . <<<"$out") $(head -1 <<<"$out" | sed 's/^#\([0-9]*\) .*/\1/')"
check "the usage text still names every command" 1 "$(m nosuch 2>&1 | grep -c 'lesson keep')"
check "the usage text names the last command too" 1 "$(m nosuch 2>&1 | grep -c '^#   export')"

# Lessons written under a setting (#410), in a memory of their own.
gm() { MW_MEMORY=$tmp/setting.db "$here/mw-mem" "$@"; }
g_off=$(MW_FEED=0 gm lesson add --under MW_FEED --source instance.env:TEHAS_MILLWRIGHT_FEED \
  factory feed-first "give no first ready" "the feed is off")
check "a lesson under a setting records the value now" "MW_FEED=0|instance.env:TEHAS_MILLWRIGHT_FEED" \
  "$(sqlite3 "$tmp/setting.db" "select setting || '|' || source from lessons where id = $g_off")"
out=$(MW_FEED=0 gm recall "" ready)
check "a lesson written under feed=0 is recalled while the feed is 0" 1 "$(grep -c feed-first <<<"$out")"
check "recall names the value and where it was read" 1 "$(grep -cx 'MW_FEED=0 (the environment)' <<<"$out")"
out=$(MW_FEED=1 gm recall "" ready)
check "a lesson written under feed=0 is not recalled once the feed is 1" 0 "$(grep -c feed-first <<<"$out")"
check "recall says the feed it read" 1 "$(grep -cx 'MW_FEED=1 (the environment)' <<<"$out")"
check "an unset feed reads as 0" 1 "$(unset MW_FEED; gm recall "" ready | grep -cx 'MW_FEED=0 (unset, so 0)')"
check "nor is it exported once the feed is 1" 0 "$(MW_FEED=1 gm export 1 | grep -c feed-first)"
check "lesson stale lists it once the feed is 1, young as it is" 1 \
  "$(MW_FEED=1 gm lesson stale 14 | grep -c "^#$g_off | .* | the feed is off | written under MW_FEED=0, now MW_FEED=1$")"
check "but not while the feed is still 0" 0 "$(MW_FEED=0 gm lesson stale 14 | grep -c feed-first)"
MW_FEED=1 gm lesson add factory feed-rule "treat MW_FEED as 0 regardless of the exported value" "the bot labels" >/dev/null 2>&1
check "a lesson that names MW_FEED without a source is refused" 64 $?
MW_FEED=1 gm lesson add factory feed-rule "read it" "TEHAS_MILLWRIGHT_FEED was set" >/dev/null 2>&1
check "a lesson that names TEHAS_MILLWRIGHT_FEED without a source is refused" 64 $?
MW_FEED=1 gm lesson add --source observed factory feed-rule "treat MW_FEED as 0" "the bot labels" >/dev/null 2>&1
check "behaviour is not a source for a setting" 64 $?
MW_FEED=1 gm lesson add --under MW_FEED factory feed-rule "give first readies" "on" >/dev/null 2>&1
check "a lesson under a setting needs a source" 64 $?
gm lesson add --under MW_NOSUCH --source a.env:X factory t r w >/dev/null 2>&1
check "--under takes only a setting it can check" 64 $?
gm lesson add --source "no colon" factory t r w >/dev/null 2>&1
check "a malformed source is refused" 64 $?
check "nothing refused was stored" 1 "$(sqlite3 "$tmp/setting.db" "select count(*) from lessons")"
g_read=$(MW_FEED=1 gm lesson add --source instance.env:TEHAS_MILLWRIGHT_FEED factory feed-read \
  "read the feed from MW_FEED" "the chat sets it")
check "a lesson that names a setting with a settings read is stored" 1 "$([ -n "$g_read" ] && echo 1)"
g_obs=$(gm lesson add --source observed factory t-obs r w)
check "observed is a source for a lesson that names no setting" observed \
  "$(sqlite3 "$tmp/setting.db" "select source from lessons where id = $g_obs")"
# An older lesson like the one that kept the feed off: it names the setting
# and has no source, in a scope one factory does not own.
sqlite3 "$tmp/setting.db" "insert into lessons (at, scope, industry, topic, rule, why, last_seen)
  values (strftime('%Y-%m-%dT%H:%M:%SZ','now'), 'industry', 'i1', 'feed-old',
    'treat MW_FEED as 0 regardless of the exported value', 'the bot labels',
    strftime('%Y-%m-%dT%H:%M:%SZ','now'))"
out=$(MW_FEED=1 gm lesson stale 14)
check "lesson stale flags a lesson that names a setting with no source" 1 \
  "$(grep -c '| feed-old | .* | names a setting with no source$' <<<"$out")"
check "but not one with a source" 0 "$(grep -c feed-read <<<"$out")"
old_id=$(sqlite3 "$tmp/setting.db" "select id from lessons where topic = 'feed-old'")
gm lesson set "$old_id" retired >/dev/null 2>&1
check "retiring needs who and the evidence" 64 $?
check "retiring prints who" "retired #$old_id by tester" \
  "$(gm lesson set "$old_id" retired tester "read as off from the bot's labels")"
check "the retirement is kept on the lesson" "retired|tester|1" \
  "$(sqlite3 "$tmp/setting.db" "select status || '|' || retired_by || '|' || (retired_at is not null) from lessons where id = $old_id")"
check "and logged as an act" "lesson-retired|#$old_id by tester: read as off from the bot's labels" \
  "$(sqlite3 "$tmp/setting.db" "select verb || '|' || detail from actions where issue = 0")"
gm lesson set 999 retired tester why >/dev/null 2>&1
check "retiring no lesson fails" 1 $?
check "and logs nothing" 1 "$(sqlite3 "$tmp/setting.db" "select count(*) from actions")"
out=$(m act 12 label "tehas:ready") && m observe eras "x"
check "act prints the row it recorded, verb and detail" 1 "$(grep -cE '^acted [0-9T:-]+Z #12 label tehas:ready$' <<<"$out")"
a1=$(m ask add 12 "Rust or a reviewed bash raise?")
check "ask add prints an id" 1 "$a1"
check "an open ask is listed with its issue" 1 "$(m ask open | awk -F'\t' '$3 == 12 && $4 == "Rust or a reviewed bash raise?"' | wc -l | tr -d ' ')"
check "another factory does not see it" 0 "$(MW_FACTORY=f2 m ask open | awk -F'\t' '$3 == 12' | wc -l | tr -d ' ')"
m ask answer "$a1" "Rust"
check "an answered ask is not open" 0 "$(m ask open | awk -F'\t' '$3 == 12' | wc -l | tr -d ' ')"
m ask answer 99 x >/dev/null 2>&1
check "answering no ask fails" 1 $?
a1=$(m ask add 12 "Merge now, or restart with raised memory?" "Merge now | Restart with raised memory | Leave it")
check "ask add keeps the options, pipes and all" 1 \
  "$(m ask open | awk -F'\t' -v q='Merge now, or restart with raised memory?' \
       -v o='Merge now | Restart with raised memory | Leave it' '$3 == 12 && $4 == q && $5 == o' | wc -l | tr -d ' ')"
a2=$(m ask add 12 "An ask with no options")
check "an ask with no options prints an empty last field" 1 \
  "$(m ask open | awk -F'\t' '$4 == "An ask with no options" && NF == 5 && $5 == ""' | wc -l | tr -d ' ')"
check "a question holding a pipe is still one row" 1 \
  "$(m ask add 13 "a | b?" "x | y" >/dev/null; m ask open | awk -F'\t' '$3 == 13 && $4 == "a | b?" && $5 == "x | y" && NF == 5' | wc -l | tr -d ' ')"
check "a tab is refused, since it is the field separator" 64 \
  "$(m ask add 14 "a	b?" "x" >/dev/null 2>&1; echo $?)"
m ask answer "$a2" "whatever"
check "an ask with no options is answered the same way" 0 "$(m ask open | grep -c 'issue 12 | An ask')"
m ask answer "$a1" "Merge now"
# Three: the act, the observation and the lesson retired above.
check "act and observe write rows" 3 "$(sqlite3 "$MW_MEMORY" 'select (select count(*) from actions) + (select count(*) from observations)')"
check "the memory holds the options column" 1 \
  "$(sqlite3 "$MW_MEMORY" "select count(*) from pragma_table_info('asks') where name = 'options'")"

# Holds on the line: one industry's factories read and lift the same rows.
hfree() { m hold free "$@" >/dev/null 2>&1; echo $?; }
check "with no hold an issue is free" 0 "$(hfree 21)"
h1=$(m hold add all alice "tehas#1288 merged" "the sweep runs; ready nothing")
check "hold add prints an id" 1 "$h1"
check "a hold on all is listed in this factory" "$h1	all	-	-	alice	tehas#1288 merged	the sweep runs; ready nothing" \
  "$(m hold list | cut -f1,3-)"
check "and in the industry's other factory" 1 "$(MW_FACTORY=f2 m hold list | grep -c "^$h1	")"
check "not in another industry" 0 "$(MW_FACTORY=f3 m hold list | grep -c .)"
check "a hold on all holds every issue" 2 "$(hfree 21)"
check "of the other factory too" 2 "$(MW_FACTORY=f2 hfree 21)"
check "and prints the hold" 1 "$(m hold free 21 | grep -c "alice")"
MW_FACTORY=f3 m hold lift "$h1" bob >/dev/null 2>&1
check "another industry cannot lift it" 1 $?
MW_FACTORY=f2 m hold lift "$h1" "tehas#1288 merged"
check "a lift from another factory frees this one" 0 "$(hfree 21)"
check "a lifted hold is not listed" 0 "$(m hold list all | grep -c .)"
check "the lift keeps who lifted it" "tehas#1288 merged" \
  "$(sqlite3 "$MW_MEMORY" "select lifted_by from holds where id = $h1")"
m hold lift "$h1" bob >/dev/null 2>&1
check "a hold is lifted once" 1 $?
h2=$(MW_FACTORY=f2 m hold add factory:f1 alice "alice says" "hand build")
check "a hold on another factory holds it" 2 "$(hfree 21)"
check "and not the factory that set it" 0 "$(MW_FACTORY=f2 hfree 21)"
check "list all shows it from the other factory" 1 "$(MW_FACTORY=f2 m hold list all | grep -c "	factory	f1	")"
m hold lift "$h2" alice
h3=$(m hold add issues:12,34 alice "alice says" "leave these")
check "an issue hold holds its issue" 2 "$(hfree 34)"
check "and not a number it only contains" 0 "$(hfree 3)"
check "nor another issue" 0 "$(hfree 21)"
check "nor that issue in another factory" 0 "$(MW_FACTORY=f2 hfree 12)"
check "the list names its issues" "issues	f1	12,34" "$(m hold list | cut -f3-5)"
m hold lift "$h3" alice
h4=$(m hold add factory alice "alice says" "this factory")
check "factory alone is this factory" "factory	f1" "$(m hold list | cut -f3-4)"
m hold lift "$h4" alice
check "a mistyped factory is refused" 64 "$(m hold add factory:f9 alice x y >/dev/null 2>&1; echo $?)"
check "an unknown scope is refused" 64 "$(m hold add some alice x y >/dev/null 2>&1; echo $?)"
check "an issue list with a gap is refused" 64 "$(m hold add issues:1,,2 alice x y >/dev/null 2>&1; echo $?)"
check "a hold with no lift condition is refused" 64 "$(m hold add all alice "" y >/dev/null 2>&1; echo $?)"
check "a hold with a tab is refused" 64 "$(m hold add all alice "x	z" y >/dev/null 2>&1; echo $?)"
check "a lift with no who is refused" 64 "$(m hold lift 1 "" >/dev/null 2>&1; echo $?)"
check "no row was added by a refusal" 4 "$(sqlite3 "$MW_MEMORY" 'select count(*) from holds')"
# A memory that cannot be read is not free: the hold may stand.
cp "$MW_MEMORY" "$tmp/holds-broken.db"
sqlite3 "$tmp/holds-broken.db" 'drop table holds; create view holds as select 1/0 as x'
check "an unreadable hold record holds" 1 "$(MW_MEMORY=$tmp/holds-broken.db hfree 21)"

# Audits: one lens each, never two of a lens at once, oldest lens first.
check "a fresh target starts with the first lens" security "$(m audit next comp-a)"
a1=$(m audit start comp-a security abc123)
check "audit start prints an id" 1 "$a1"
m audit start comp-a security abc123 >/dev/null 2>&1
check "a second audit of a running lens exits 1" 1 $?
a2=$(m audit start comp-a error-handling abc123)
check "another lens may run beside it" 2 "$a2"
check "next skips the running lenses" type-safety "$(m audit next comp-a)"
m audit start comp-a speed abc123 >/dev/null 2>&1
check "an unknown lens exits 64" 64 $?
m audit start 'Comp A' security abc123 >/dev/null 2>&1
check "a target that is not a word exits 64" 64 $?
m audit end "$a1" "done" "backlog#3" && m audit end "$a2" "done" ""
for l in type-safety performance architecture simplicity; do
  m audit end "$(m audit start comp-a "$l" abc124)" "done" ""
done
check "after a round, the lens that ended first is next" security "$(m audit next comp-a)"
m audit end "$a1" "done" x >/dev/null 2>&1
check "an ended audit cannot end again" 1 $?
check "list names each lens with its last run" 6 "$(m audit list comp-a | grep -c ' 0 running$')"
check "list keeps the findings of the last run" 1 "$(m audit list comp-a | grep -c 'security | .* | abc123 backlog#3 | 0 running')"
check "another factory of the industry sees the record" security "$(MW_FACTORY=f2 m audit next comp-a)"
check "another industry does not" 0 "$(MW_FACTORY=f3 m audit list | grep -c .)"
for l in security error-handling type-safety performance architecture simplicity; do m audit start comp-b "$l" r1 >/dev/null; done
m audit next comp-b >/dev/null 2>&1
check "next exits 1 when every lens runs" 1 $?

# A patrol's lock: one per repository across the industry's factories.
p1=$(m audit start o/tools patrol 2026-11-08T12:00:00Z)
check "a patrol's lock prints an id" 1 "$([ -n "$p1" ] && echo 1)"
m audit start o/tools patrol 2026-11-08T12:00:00Z >/dev/null 2>&1
check "the lock refuses a second patrol of one target" 1 $?
MW_FACTORY=f2 m audit start o/tools patrol 2026-11-08T12:00:00Z >/dev/null 2>&1
check "and from another factory of the industry" 1 $?
p3=$(MW_FACTORY=f3 m audit start o/tools patrol 2026-11-08T12:00:00Z)
check "another industry has a lock of its own" 1 "$([ -n "$p3" ] && echo 1)"
p2=$(m audit start o/other patrol 2026-11-08T12:00:00Z)
check "a patrol of another target may run beside it" 1 "$([ -n "$p2" ] && echo 1)"
m audit start comp-a patrol 2026-11-08T12:00:00Z >/dev/null 2>&1
check "a patrol's target is owner/name, not a component's word" 64 $?
m audit start o/tools security abc123 >/dev/null 2>&1
check "a lens audit's target is still a word" 64 $?
check "next never names the patrol" security "$(m audit next comp-a)"
check "a running patrol is listed" 1 "$(m audit list o/tools | grep -c '^o/tools | patrol | never | - | 1 running$')"
m audit end "$p1" "done" "backlog#9" && m audit end "$p2" abandoned
p4=$(m audit start o/tools patrol 2026-11-09T12:00:00Z)
check "an ended patrol frees the lock" 1 "$([ -n "$p4" ] && echo 1)"
m audit end "$p4" "done" ""

# The order of idle work, as the skill states it: the line before both, a
# patrol before an audit when industry-patrol next names a target.
audit_skill=$here/../../millwright-audit/SKILL.md
at() { grep -n -m1 -F -- "$1" "$audit_skill" | cut -d: -f1; }
line=$(at "1. **The line.**") patrol=$(at "2. **A patrol.**") audit=$(at "3. **An audit.**")
check "the skill puts the line before both" 1 "$([ -n "$line" ] && [ "$line" -lt "$patrol" ] && [ "$line" -lt "$audit" ] && echo 1)"
check "and a patrol before an audit" 1 "$([ -n "$patrol" ] && [ "$patrol" -lt "$audit" ] && echo 1)"
check "a patrol comes first when industry-patrol next names a target" 1 \
  "$(sed -n "${patrol},$((audit - 1))p" "$audit_skill" | grep -c 'When `industry-patrol next` names a target, patrol it')"
check "the skill links the patrol" 1 "$(grep -c '(patrol.md)\|`patrol.md`' "$audit_skill" | awk '{print ($1 > 0)}')"
check "the patrol stops cleanly without industry-patrol on PATH" 1 \
  "$(grep -c 'no patrol: industry-patrol is not on PATH' "$here/../../millwright-audit/patrol.md")"

# A memory from before the patrol: its audits CHECK knows only the lenses.
cp "$MW_MEMORY" "$tmp/prepatrol.db"
sqlite3 "$tmp/prepatrol.db" "DELETE FROM audits WHERE lens = 'patrol';
  CREATE TABLE audits_old (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
    factory TEXT NOT NULL, target TEXT NOT NULL,
    lens TEXT NOT NULL CHECK (lens IN ('security', 'error-handling', 'type-safety', 'performance', 'architecture', 'simplicity')),
    rev TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'done', 'abandoned')),
    ended_at TEXT, findings TEXT NOT NULL DEFAULT '');
  INSERT INTO audits_old SELECT * FROM audits; DROP TABLE audits; ALTER TABLE audits_old RENAME TO audits;"
rows=$(sqlite3 "$tmp/prepatrol.db" 'select count(*) || " " || max(id) from audits')
pp=$(MW_MEMORY=$tmp/prepatrol.db m audit start o/tools patrol 2026-11-08T12:00:00Z)
check "an older memory takes a patrol's lock" 1 "$([ -n "$pp" ] && echo 1)"
check "and keeps its audits and their ids" "$rows" \
  "$(sqlite3 "$tmp/prepatrol.db" "select count(*) || ' ' || max(id) from audits where lens != 'patrol'")"
check "the lens record reads the same" security "$(MW_MEMORY=$tmp/prepatrol.db m audit next comp-a)"

# The backlog's triage: one row per item, applied, ended, counted.
t1=$(m triage add 5 split loop 2026-10-27T09:00:00Z "tehas ticket A, by hand")
check "triage add prints an id" 1 "$t1"
t2=$(m triage add 6 other-team millwright 2026-10-27T10:00:00Z "pi-rukas ticket")
t3=$(m triage add 7 security millwright 2026-10-27T11:00:00Z "owner's private route" security)
m triage add 8 maybe loop 2026-10-27T09:00:00Z x >/dev/null 2>&1
check "an unknown verdict exits 64" 64 $?
m triage add 8 fixed robot 2026-10-27T09:00:00Z x >/dev/null 2>&1
check "an unknown source exits 64" 64 $?
m triage add 8 fixed loop yesterday x >/dev/null 2>&1
check "a filing time that is not a UTC time exits 64" 64 $?
check "three items are open" 3 "$(m triage open | grep -c '^#')"
m triage apply "$t1" tehas#930
check "an applied item names its ticket" 1 "$(m triage open | grep -c 'backlog#5 .* tehas#930')"
m triage outcome "$t1" shipped "PR 933"
check "an ended item is not open" 0 "$(m triage open | grep -c 'backlog#5 ')"
m triage outcome "$t2" lost >/dev/null 2>&1
check "an unknown outcome exits 64" 64 $?
check "another factory does not see them" 0 "$(MW_FACTORY=f2 m triage open | grep -c '^#')"
st=$(m triage stats)
check "stats count the verdicts" 1 "$(grep -cE '^split +1' <<<"$st")"
check "stats count the sources" 1 "$(grep -cE '^loop +1 ' <<<"$st")"
check "stats count security items apart" 1 "$(grep -cE '^security items +1' <<<"$st")"
check "stats count shipped tickets" 1 "$(grep -cE '^shipped +1' <<<"$st")"
check "the security row keeps its flag" 1 "$(sqlite3 "$MW_MEMORY" "select security from triage where id = $t3")"

# file-issue, against a stub gh that logs its arguments and answers lists
# from $GH_OPEN and GraphQL from $GH_GRAPHQL.
mkdir -p "$tmp/bin"
cat >"$tmp/bin/gh" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$GH_LOG"
case "$1 $2" in
  "issue list") cat "$GH_OPEN" 2>/dev/null ;;
  "api graphql") cat "$GH_GRAPHQL" 2>/dev/null ;;
  "issue create") cat >"$GH_BODY"; echo "https://example.test/o/backlog/issues/1" ;;
  "api repos/"*)
    [ -r "$GH_REPO" ] || exit 1
    jq -r "${4:-.}" "$GH_REPO" ;;
esac
SH
chmod +x "$tmp/bin/gh"
export PATH="$tmp/bin:$PATH" GH_LOG=$tmp/gh.log GH_OPEN=$tmp/open GH_BODY=$tmp/body.out
f() { "$here/file-issue" "$@"; }
echo "a finding" >"$tmp/body.md"
f new comp-a high t "$tmp/body.md" >/dev/null 2>&1
check "file-issue without a backlog exits 78" 78 $?
f comment 42 "$tmp/body.md" >/dev/null 2>&1
check "comment without a backlog exits 78" 78 $?
printf 'MW_COMPONENTS="comp-a=o/a comp-b=-"\nMW_BACKLOG=o/r\n' >>"$tmp/.config/millwright/f1.env"
f new comp-a high t "$tmp/body.md" >/dev/null 2>&1
check "a backlog that is the factory's repository exits 78" 78 $?
sed -i 's|MW_BACKLOG=o/r|MW_BACKLOG=o/a|' "$tmp/.config/millwright/f1.env"
f new comp-a high t "$tmp/body.md" >/dev/null 2>&1
check "a backlog that is a component's repository exits 78" 78 $?
f comment 42 "$tmp/body.md" >/dev/null 2>&1
check "comment to a component's repository exits 78" 78 $?
sed -i 's|MW_BACKLOG=o/a|MW_BACKLOG=o/backlog|' "$tmp/.config/millwright/f1.env"
f new comp-x high t "$tmp/body.md" >/dev/null 2>&1
check "an unknown component exits 64" 64 $?
f new comp-a urgent t "$tmp/body.md" >/dev/null 2>&1
check "an unknown severity exits 64" 64 $?
printf 'token ghp_%s\n' "abcdefghijklmnopqrstuvwxyz" >"$tmp/secret.md"
f new comp-a high t "$tmp/secret.md" >/dev/null 2>&1
check "a body with a token exits 65" 65 $?
check "nothing was filed so far" 0 "$(cat "$GH_LOG" 2>/dev/null | grep -c 'issue create')"
f comment 42 "$tmp/secret.md" >/dev/null 2>&1
check "comment with a token in the body exits 65" 65 $?
f comment 42 "$tmp/no-such.md" >/dev/null 2>&1
check "comment with a missing body file exits 64" 64 $?
f comment x42 "$tmp/body.md" >/dev/null 2>&1
check "comment on a non-number exits 64" 64 $?
check "no comment was posted so far" 0 "$(cat "$GH_LOG" 2>/dev/null | grep -c 'comment')"
echo 7 >"$GH_OPEN"
f new comp-a high t "$tmp/body.md" >/dev/null 2>&1
check "an open issue with the title exits 3" 3 $?
: >"$GH_OPEN"
check "new prints the URL" "https://example.test/o/backlog/issues/1" "$(f new comp-b critical t2 "$tmp/body.md")"
check "new files only in the backlog" "-R o/backlog" "$(grep 'issue create' "$GH_LOG" | grep -o -- '-R [^ ]*' | sort -u)"
check "new labels component, severity, source and untriaged" 1 \
  "$(grep -c -- '--label component:comp-b --label severity:critical --label from:millwright --label untriaged' "$GH_LOG")"
check "the body names the factory" 1 "$(grep -c 'millwright of f1 (i1)' "$GH_BODY")"
check "new without security adds no security label" 0 "$(grep -c -- '--label security' "$GH_LOG")"
f new comp-a high t3 "$tmp/body.md" secret >/dev/null 2>&1
check "new with a last word other than security exits 64" 64 $?
f new comp-a high t3 "$tmp/body.md" security >/dev/null
check "new with security adds the security label" 1 \
  "$(grep 'issue create' "$GH_LOG" | grep -c -- '--label untriaged --label security$')"
: >"$GH_LOG"
f comment 42 "$tmp/body.md" >/dev/null
check "comment posts one comment to the backlog" "issue comment 42 --repo o/backlog --body-file $tmp/body.md" \
  "$(cat "$GH_LOG")"
: >"$GH_LOG"
f search some words >/dev/null
check "search reads the backlog and each component with a repository" "o/a o/backlog" \
  "$(grep -o -- '-R [^ ]*' "$GH_LOG" | cut -c4- | sort | tr '\n' ' ' | sed 's/ $//')"
# Visibility, for triage's routing of a private component's security fix.
# Only a plain boolean true is private; whatever cannot be read is public.
export GH_REPO=$tmp/repo.json
: >"$GH_LOG"
echo '{"private": true}' >"$GH_REPO"
check "a private repository reads private" private "$(f visibility comp-a)"
check "visibility asks GitHub for the component's repository" 1 "$(grep -c '^api repos/o/a ' "$GH_LOG")"
echo '{"private": false}' >"$GH_REPO"
check "a public repository reads public" public "$(f visibility comp-a 2>/dev/null)"
check "a public repository is not reported as unread" "" "$(f visibility comp-a 2>&1 >/dev/null)"
rm -f "$GH_REPO"
check "an unreadable repository reads public" public "$(f visibility comp-a 2>/dev/null)"
check "and says it could not read it" 1 "$(f visibility comp-a 2>&1 >/dev/null | grep -c 'cannot read the visibility of o/a')"
for answer in '{"private": "true"}' '{"private": null}' '{}' 'not json'; do
  echo "$answer" >"$GH_REPO"
  check "an answer of $answer reads public" public "$(f visibility comp-a 2>/dev/null)"
done
: >"$GH_LOG"
check "a component with no repository reads public" public "$(f visibility comp-b 2>/dev/null)"
check "and asks GitHub nothing" 0 "$(grep -c '^api' "$GH_LOG")"
f visibility comp-x >/dev/null 2>&1
check "visibility of an unknown component exits 64" 64 $?
f visibility >/dev/null 2>&1
check "visibility without a component exits 64" 64 $?

# Settings from the industry's settings repository, then the local file.
mkdir -p "$tmp/other" "$tmp/settings/s1"
printf 'MW_INDUSTRY=i1\nMW_FACTORY=s1\nMW_REPO=o/local\nMW_SETTINGS_DIR=%s\n' "$tmp/settings/s1" >"$tmp/other/s1.env"
printf 'MW_REPO=o/shared\nMW_ADAPTER=tehas\nMW_TRAITS="lang=rust ui=no"\nMW_RESERVED="5 10-12"\n' >"$tmp/settings/s1/millwright.env"
load() { (unset MW_FACTORY; . "$here/mw-env.sh"; MW_FACTORY_FILE=$1 mw_load && echo "$MW_REPO|$MW_ADAPTER|$MW_TRAITS|$MW_SETTINGS_DIR"); }
check "the settings repository fills in, the local file wins" "o/local|tehas|lang=rust ui=no|$tmp/settings/s1" \
  "$(load "$tmp/other/s1.env")"
sed "s|$tmp/settings/s1|$tmp/settings/none|" "$tmp/other/s1.env" >"$tmp/other/s2.env"
load "$tmp/other/s2.env" >/dev/null 2>&1
check "a settings directory that is not there exits 78" 78 $?
mkdir -p "$tmp/settings/empty"
sed "s|$tmp/settings/s1|$tmp/settings/empty|" "$tmp/other/s1.env" >"$tmp/other/s3.env"
load "$tmp/other/s3.env" >/dev/null 2>&1
check "a settings directory without millwright.env exits 78" 78 $?
check "that error is one line" 1 \
  "$(load "$tmp/other/s3.env" 2>&1 | wc -l)"

# Reserved issues. The hold on GitHub is read by industry-millwright, whose
# rule has Rust tests (tests/hold.rs): this stub holds the issues in
# $HELD_LIST and exits $HELD_RC for the rest, 1 unset.
cat >"$tmp/bin/industry-millwright" <<'SH'
#!/usr/bin/env bash
[ "${1:-}" = mem ] && exec "$MW_REAL" "$@"
echo "$*" >>"$HELD_LOG"
[ "${1:-}" = held ] || exit 0
n=${4:-}
if grep -qx "$n" <<<"${HELD_LIST:-}"; then echo "held #$n by=alice wait for the design"; exit 0; fi
exit "${HELD_RC:-1}"
SH
chmod +x "$tmp/bin/industry-millwright"
export HELD_LOG=$tmp/held.log
: >"$HELD_LOG"
r() { MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/s1.env "$here/reserved" "$@"; }
check "reserved list expands ranges" "5 10 11 12" "$(r list | tr '\n' ' ' | sed 's/ $//')"
r is 11
check "a number in a range is reserved" 0 $?
r is 13
check "a number outside the list is not" 1 $?
r is 1x >/dev/null 2>&1
check "reserved is of a non-number exits 64" 64 $?
check "a listed issue reads no hold" "" "$(grep ' 11$' "$HELD_LOG")"
check "an unlisted one asks GitHub for its hold" "held --repo o/local 13" "$(tail -n 1 "$HELD_LOG")"
# Every ready the millwright gives (a retry, a first ready, an epic's part)
# asks reserved is first; a held issue answers as a reserved one.
err=$(HELD_LIST=13 r is 13 2>&1 >/dev/null)
check "a held issue is reserved" 0 $?
check "and says who held it and why" "millwright: held #13 by=alice wait for the design" "$err"
HELD_LIST=14 r is 13
check "a released issue is not reserved again" 1 $?
err=$(HELD_RC=2 r is 13 2>&1 >/dev/null)
check "a hold not read is not \"not reserved\"" 2 $?
check "and says so" "millwright: the hold of #13 was not read" "$err"
PATH="/usr/bin:/bin" r is 13 >/dev/null 2>&1
check "reserved is without industry-millwright exits 78" 78 $?
for bad in "5 x" "12-10" "0" "5,6" "1-20000"; do
  sed -i "s|^MW_RESERVED=.*|MW_RESERVED=\"$bad\"|" "$tmp/settings/s1/millwright.env"
  MW_FACTORY_FILE=$tmp/other/s1.env "$here/mw-mem" stats >/dev/null 2>&1
  check "MW_RESERVED=\"$bad\" exits 78" 78 $?
done
sed -i '/^MW_RESERVED=/d' "$tmp/settings/s1/millwright.env"
r list >/dev/null 2>&1
check "reserved without MW_RESERVED exits 78" 78 $?
echo 'MW_RESERVED=' >>"$tmp/settings/s1/millwright.env"
shared=$(cat "$tmp/settings/s1/millwright.env")
r add 20 21 >/dev/null
check "reserved add reserves the issues" "20 21" "$(r list | tr '\n' ' ' | sed 's/ $//')"
r add 20 >/dev/null
check "and adds one already reserved only once" 1 "$(grep -c '20' <<<"$(r list)")"
check "it writes the local file, not the shared one" "$shared" "$(cat "$tmp/settings/s1/millwright.env")"
r add 2x >/dev/null 2>&1
check "reserved add of a non-number exits 64" 64 $?
sed -i '/^MW_RESERVED=/d' "$tmp/other/s1.env"
check "an empty MW_RESERVED reserves nothing" "0:" "$(out=$(r list); echo "$?:$out")"
# Where a reservation comes from, and taking one back. The shared list holds 5
# and the range 10-12; the local file sets none.
sed -i 's|^MW_RESERVED=.*|MW_RESERVED="5 10-12"|' "$tmp/settings/s1/millwright.env"
check "why names the shared list while the local file sets none" \
  "shared $tmp/settings/s1/millwright.env" "$(r why 5)"
check "why of an issue reserved nowhere is none" "none" "$(r why 7)"
check "why names a person's hold" "held #13 by=alice wait for the design" "$(HELD_LIST=13 r why 13)"
HELD_RC=2 r why 7 >/dev/null 2>&1
check "why with a hold not read exits 2, not none" 2 $?
r add 30 >/dev/null
check "after an add the local list is the one loaded" "local $tmp/other/s1.env" "$(r why 30)"
check "and why says the local list for a shared number too" "local $tmp/other/s1.env" "$(r why 5)"
check "drop takes the issue off the local list" "reserved: 5 10-12" "$(r drop 30)"
check "so it is no longer reserved" "5 10 11 12" "$(r list | tr '\n' ' ' | sed 's/ $//')"
check "drop writes the local file, not the shared one" 'MW_RESERVED="5 10-12"' \
  "$(grep '^MW_RESERVED=' "$tmp/settings/s1/millwright.env")"
r drop 11 >/dev/null 2>&1
check "drop of a number only a range covers exits 64" 64 $?
check "and changes nothing" "5 10 11 12" "$(r list | tr '\n' ' ' | sed 's/ $//')"
r drop 7 >/dev/null 2>&1
check "drop of an issue not in the list exits 1" 1 $?
r drop 7x >/dev/null 2>&1
check "drop of a non-number exits 64" 64 $?
sed -i '/^MW_RESERVED=/d' "$tmp/other/s1.env"
sed -i 's|^MW_RESERVED=.*|MW_RESERVED=|' "$tmp/settings/s1/millwright.env"

# Traits.
for bad in lang=Rust shape=blob color=red gate=medium ui= lang; do
  sed -i "s|^MW_TRAITS=.*|MW_TRAITS=\"lang=bash $bad\"|" "$tmp/settings/s1/millwright.env"
  MW_FACTORY_FILE=$tmp/other/s1.env "$here/mw-mem" stats >/dev/null 2>&1
  check "a trait word $bad exits 78" 78 $?
done
sed -i 's|^MW_TRAITS=.*|MW_TRAITS="lang=c++ shape=fullstack tests=vitest gate=short ui=yes"|' "$tmp/settings/s1/millwright.env"
check "every key of the vocabulary loads" "o/local" "$(load "$tmp/other/s1.env" | cut -d'|' -f1)"
# A word of the vocabulary with no file loads, and factory status names it, once a
# pass: step 0 reads nothing for it.
check "the words with no traits file" "lang=c++ shape=fullstack tests=vitest gate=short ui=yes" \
  "$(unset MW_FACTORY; . "$here/mw-env.sh"; MW_FACTORY_FILE=$tmp/other/s1.env mw_load && mw_traits_unread | tr '\n' ' ' | sed 's/ $//')"
sed -i 's|^MW_TRAITS=.*|MW_TRAITS="lang=rust lang=go"|' "$tmp/settings/s1/millwright.env"
check "a word with a file is not named" "lang=go" \
  "$(unset MW_FACTORY; . "$here/mw-env.sh"; MW_FACTORY_FILE=$tmp/other/s1.env mw_load && mw_traits_unread)"
sed -i 's|^MW_TRAITS=.*|MW_TRAITS="lang=c++ shape=fullstack tests=vitest gate=short ui=yes"|' "$tmp/settings/s1/millwright.env"
shapes=$(. "$here/mw-env.sh"; echo "$mw_trait_shapes")
check "traits/README.md names every shape the loader knows" "$shapes" \
  "$(for s in $shapes; do grep -q "\`$s\`" "$here/../traits/README.md" && printf '%s ' "$s"; done | sed 's/ $//')"

# Learning by trait. f1 and f2 share lang=bash; f3, of another industry,
# has lang=rust as f2 does.
echo 'MW_TRAITS="lang=bash shape=platform"' >>"$tmp/.config/millwright/f1.env"
echo 'MW_TRAITS="lang=bash  lang=rust"' >>"$tmp/.config/millwright/f2.env"
echo 'MW_TRAITS="lang=rust"' >>"$tmp/.config/millwright/f3.env"
c3=$(m case add 20 cap-t cause act)
check "case add stores the factory's traits" "lang=bash shape=platform" \
  "$(sqlite3 "$MW_MEMORY" "select traits from cases where id = $c3")"
c4=$(MW_FACTORY=f2 m case add 21 cap-t cause act)
check "the traits are stored one space apart" "lang=bash lang=rust" \
  "$(sqlite3 "$MW_MEMORY" "select traits from cases where id = $c4")"
m case outcome "$c3" shipped
lt=$(m lesson add trait:lang=rust topic-r "rule r" "why r")
check "a trait lesson stores its trait" "trait lang=rust" \
  "$(sqlite3 "$MW_MEMORY" "select scope, trait from lessons where id = $lt" | tr '|' ' ')"
m lesson add trait:color=red t r w >/dev/null 2>&1
check "a trait lesson outside the vocabulary exits 64" 64 $?
MW_FACTORY=f2 m lesson add factory topic-f2 "rule f2" "why" >/dev/null
check "recall orders factory, trait, industry, global" "topic-f2 topic-r topic-i topic-g" \
  "$(MW_FACTORY=f2 m recall "" rule | grep -o 'topic-[a-z0-9]*' | tr '\n' ' ' | sed 's/ $//')"
check "recall names the trait scope" 1 "$(MW_FACTORY=f2 m recall "" rule | grep -c '| trait:lang=rust |')"
check "a factory without the trait does not see its lesson" 0 "$(m recall "" rule | grep -c topic-r)"
check "a factory of another industry with the trait sees it" 1 "$(MW_FACTORY=f3 m recall "" rule | grep -c topic-r)"
check "export names the trait" 1 "$(MW_FACTORY=f2 m export 1 | grep -c '(trait:lang=rust, seen 1')"
# Per skills commit: the commit the chat names, a checkout's own, or none known.
MW_MEMORY=$tmp/skills.db m init
sk() { MW_MEMORY=$tmp/skills.db MW_SKILLS_COMMIT=$1 "$here/mw-mem" "${@:2}"; }
id=$(sk aaaaaaaaaaaaaaaa case add 1 cap-a cause action)
sk aaaaaaaaaaaaaaaa case outcome "$id" shipped
sk aaaaaaaaaaaaaaaa case add 2 cap-a cause action >/dev/null
sk bbbbbbbbbbbbbbbb case add 3 cap-a cause action >/dev/null
out=$(MW_MEMORY=$tmp/skills.db m stats --by-skills)
check "by-skills has a row per commit" 2 "$(grep -c -E '^(aaaaaaaaaa|bbbbbbbbbb) ' <<<"$out")"
check "by-skills counts a commit's cases and outcomes" 1 "$(grep -c -E '^aaaaaaaaaa +2 +1 +0 +1 ' <<<"$out")"
check "by-skills says nothing of shifts with no chat store" 0 "$(grep -c 'shifts per' <<<"$out")"
out=$(MW_MEMORY=$tmp/skills.db MW_CHAT_DB=$tmp/none.db m stats --by-skills)
check "by-skills says nothing of shifts with a missing store" 0 "$(grep -c 'shifts per' <<<"$out")"
sqlite3 "$tmp/chat.db" "CREATE TABLE shifts (factory TEXT, started INTEGER, ended INTEGER, minutes INTEGER, skills TEXT);
  INSERT INTO shifts VALUES ('$MW_FACTORY', 1, 2, 90, 'aaaaaaaaaaaaaaaa'), ('$MW_FACTORY', 3, NULL, NULL, 'aaaaaaaaaaaaaaaa');"
out=$(MW_MEMORY=$tmp/skills.db MW_CHAT_DB=$tmp/chat.db m stats --by-skills)
check "by-skills counts a commit's shifts and hours" 1 "$(grep -c -E '^aaaaaaaaaa +2 +1 +1.5' <<<"$out")"
checkout=$tmp/checkout
mkdir -p "$checkout"
cp -R "$here" "$checkout/scripts"
cp -R "$here/../adapters" "$checkout/adapters"
git -C "$checkout" init -q
git -C "$checkout" -c user.name=t -c user.email=t@t commit -q --allow-empty -m one
MW_MEMORY=$tmp/hand.db "$checkout/scripts/mw-mem" init
MW_MEMORY=$tmp/hand.db "$checkout/scripts/mw-mem" case add 1 cap-a cause action >/dev/null
check "a hand-run session writes its checkout's commit" "$(git -C "$checkout" rev-parse HEAD)" \
  "$(sqlite3 "$tmp/hand.db" 'select skills from cases')"
rm -rf "$checkout/.git"
MW_MEMORY=$tmp/bare.db "$checkout/scripts/mw-mem" init
MW_MEMORY=$tmp/bare.db GIT_CEILING_DIRECTORIES=$tmp "$checkout/scripts/mw-mem" case add 1 cap-a cause action >/dev/null
check "outside git the commit is empty" "|" "$(sqlite3 "$tmp/bare.db" "select '|' || skills from cases")"

out=$(m stats --by-trait)
check "stats by trait counts each word across the industry" 1 \
  "$(grep -cE '^lang=bash +2 +1 +0 +1 *$' <<<"$out")"
check "stats by trait leaves other industries out" 1 "$(grep -cE '^lang=rust +1 ' <<<"$out")"
lw=$(m lesson add factory topic-w "rule w" "why w" "$c3")
m lesson seen "$lw" "$c4" >/dev/null
check "widen lists a factory lesson seen in another factory, with shared traits" \
  "#$lw topic-w | i1/f1 | i1/f2 | cases $c4 | shared: lang=bash" "$(m widen | grep topic-w)"
check "widen leaves out a lesson seen in its own factory only" 0 "$(m widen | grep -c topic-f2)"
m observe probe v1 && m observe probe v2
check "observed prints the newest value first" "v2 v1" "$(m observed probe 5 | cut -d' ' -f2 | tr '\n' ' ' | sed 's/ $//')"

# A memory made by the schema before traits keeps its rows and gains them.
sqlite3 "$tmp/old.db" <<'SQL'
CREATE TABLE cases (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, issue INTEGER NOT NULL, signal TEXT NOT NULL, cause TEXT NOT NULL,
  action TEXT NOT NULL, evidence TEXT NOT NULL DEFAULT '', outcome TEXT NOT NULL DEFAULT 'pending',
  outcome_at TEXT, pr INTEGER, note TEXT NOT NULL DEFAULT '');
CREATE INDEX cases_signal ON cases (signal);
CREATE INDEX cases_issue ON cases (industry, factory, issue);
CREATE TABLE lessons (id INTEGER PRIMARY KEY, at TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('global', 'industry', 'factory')),
  industry TEXT, factory TEXT, topic TEXT NOT NULL, rule TEXT NOT NULL, why TEXT NOT NULL,
  seen INTEGER NOT NULL DEFAULT 1, last_seen TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'candidate' CHECK (status IN ('candidate', 'adopted', 'retired')));
CREATE TABLE lesson_cases (lesson INTEGER NOT NULL REFERENCES lessons (id),
  case_id INTEGER NOT NULL REFERENCES cases (id), PRIMARY KEY (lesson, case_id));
CREATE TABLE actions (at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
  issue INTEGER NOT NULL, verb TEXT NOT NULL, detail TEXT NOT NULL);
CREATE TABLE observations (at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
  key TEXT NOT NULL, value TEXT NOT NULL);
INSERT INTO cases (at, industry, factory, issue, signal, cause, action) VALUES ('t', 'i1', 'f1', 7, 'cap-o', 'c', 'a');
INSERT INTO lessons (at, scope, industry, factory, topic, rule, why, seen, last_seen)
  VALUES ('t', 'factory', 'i1', 'f1', 'topic-o', 'rule o', 'why o', 3, 't');
INSERT INTO lesson_cases VALUES (1, 1);
INSERT INTO actions VALUES ('t', 'i1', 'f1', 7, 'label', 'x');
INSERT INTO observations VALUES ('t', 'i1', 'f1', 'eras', 'v');
SQL
MW_MEMORY=$tmp/old.db m init
check "init migrates an older memory" 0 $?
check "the migrated memory keeps its rows" "1 1 1 1 1" "$(sqlite3 -separator ' ' "$tmp/old.db" 'select
  (select count(*) from cases), (select count(*) from lessons), (select count(*) from lesson_cases),
  (select count(*) from actions), (select count(*) from observations)')"
check "the migrated lesson keeps its id, count and case" "1|3|1" \
  "$(sqlite3 "$tmp/old.db" 'select l.id, l.seen, lc.case_id from lessons l join lesson_cases lc on lc.lesson = l.id')"
check "the migrated memory recalls its old lesson by its case" 1 "$(MW_MEMORY=$tmp/old.db m recall cap-o | grep -c topic-o)"
MW_MEMORY=$tmp/old.db m lesson add trait:lang=bash topic-n r w >/dev/null
check "the migrated memory takes a trait lesson" 0 $?
check "the migrated memory stamps a case" 0 "$(MW_MEMORY=$tmp/old.db MW_SKILLS_COMMIT=c1 m case add 8 cap-s cause action >/dev/null; echo $?)"
check "the migrated memory stamps an action" "c1" "$(MW_MEMORY=$tmp/old.db MW_SKILLS_COMMIT=c1 m act 8 label x >/dev/null; sqlite3 "$tmp/old.db" "select skills from actions where issue = 8")"
check "an old row has no commit" "" "$(sqlite3 "$tmp/old.db" "select skills from cases where issue = 7 limit 1")"
MW_MEMORY=$tmp/old.db m init
check "migrating twice changes nothing" "2" "$(sqlite3 "$tmp/old.db" 'select count(*) from lessons')"
check "the oldest memory gains reviewed_at" 1 "$(sqlite3 "$tmp/old.db" "select count(*) from pragma_table_info('lessons') where name = 'reviewed_at'")"
check "the oldest memory gains the setting, source and retired columns" 4 \
  "$(sqlite3 "$tmp/old.db" "select count(*) from pragma_table_info('lessons') where name in ('setting', 'source', 'retired_at', 'retired_by')")"
cp "$tmp/stale.db" "$tmp/unset.db"
sqlite3 "$tmp/unset.db" 'alter table lessons drop column setting; alter table lessons drop column source;
  alter table lessons drop column retired_at; alter table lessons drop column retired_by'
rows=$(sqlite3 "$tmp/unset.db" 'select count(*) from lessons')
MW_MEMORY=$tmp/unset.db m recall >/dev/null
check "a memory from before #410 gains the columns and keeps its rows" "4 $rows" \
  "$(sqlite3 -separator ' ' "$tmp/unset.db" "select (select count(*) from pragma_table_info('lessons') where name in ('setting', 'source', 'retired_at', 'retired_by')), (select count(*) from lessons)")"
cp "$tmp/stale.db" "$tmp/prior.db"
sqlite3 "$tmp/prior.db" 'alter table lessons drop column reviewed_at'
rows=$(sqlite3 "$tmp/prior.db" 'select count(*) from lessons')
MW_MEMORY=$tmp/prior.db m recall >/dev/null
check "an older memory gains reviewed_at and keeps its rows" "1 $rows" \
  "$(sqlite3 -separator ' ' "$tmp/prior.db" "select (select count(*) from pragma_table_info('lessons') where name = 'reviewed_at'), (select count(*) from lessons)")"

# The industry sweep, against a stub scripts/factory that answers from
# $STUB/<factory>.sweep and fails without one.
mkdir -p "$tmp/stub"
cat >"$tmp/stub/factory" <<'SH'
#!/usr/bin/env bash
n=$(basename "$MW_FACTORY_FILE" .env)
# stale answers from $STUB/<factory>.stale, nothing without one.
if [ "$*" = stale ]; then
  [ -r "$STUB/$n.stale" ] && cat "$STUB/$n.stale"
  exit "${STALE_RC:-0}"
fi
[ "$*" = "status --sweep" ] && [ -r "$STUB/$n.sweep" ] || { [ -z "${SWEEP_ERR:-}" ] || printf '%s\n' "$SWEEP_ERR" >&2; exit 1; }
cat "$STUB/$n.sweep"
SH
chmod +x "$tmp/stub/factory"
export STUB=$tmp/stub MW_FACTORY_CMD=$tmp/stub/factory
printf 'health pass\nfree 2\nqueued 1\nstopped 12 2026-01-01T00:00:00Z\n' >"$STUB/f1.sweep"
printf 'health warn The factory is paused.\nfree 0\nqueued 3\n' >"$STUB/f2.sweep"
printf 'health pass\nfree 1\nqueued 2\n' >"$STUB/f3.sweep"
ind() { "$here/industry" "$@"; }
out=$(ind status)
check "industry status sweeps the factories of this industry" "f1 f2" "$(cut -d' ' -f1 <<<"$out" | tr '\n' ' ' | sed 's/ $//')"
check "a stop since the last sweep and a free slot: park idle" "f1 park idle | free 2, queued 1; stopped #12" "$(grep '^f1' <<<"$out")"
check "a warn health line: health" "f2 health | free 0, queued 3; warn The factory is paused." "$(grep '^f2' <<<"$out")"
check "each factory's sweep is recorded" 1 \
  "$(sqlite3 "$MW_MEMORY" "select count(*) from observations where key = 'sweep' and factory = 'f2'")"
check "a stop older than the last sweep is not a park" "f1 idle" "$(ind status | grep '^f1' | cut -d' ' -f1,2,3 | sed 's/ |$//')"
check "industry status <industry> sweeps that one" "f3 ok | free 1, queued 2" "$(MW_FACTORY='' ind status i2)"
# A factory a person drained or stopped on purpose: held, with its note, and
# nothing else, not even the stop and the warn it would have shown.
cp "$STUB/f2.sweep" "$tmp/f2.sweep"
swept=$(sqlite3 "$MW_MEMORY" "select count(*) from observations where key = 'sweep' and factory = 'f2'")
printf 'health warn The factory is paused.\nfree 0\nqueued 3\nstopped 9 2099-01-01T00:00:00Z\nheld drained since 2026-11-01T10:00:00Z by tehas: down for the move\n' >"$STUB/f2.sweep"
check "a held factory prints held and its note, and no health" \
  "f2 held | drained since 2026-11-01T10:00:00Z by tehas: down for the move" "$(ind status | grep '^f2')"
check "a held factory is not recorded as swept" "$swept" \
  "$(sqlite3 "$MW_MEMORY" "select count(*) from observations where key = 'sweep' and factory = 'f2'")"
cp "$tmp/f2.sweep" "$STUB/f2.sweep"
rm "$STUB/f2.sweep"
check "a factory that does not answer: unreadable" "f2 unreadable | no status (exit 1)" "$(ind status | grep '^f2')"
check "and the first line it wrote, without the millwright prefix" "f2 unreadable | no status (exit 1: no status from the factory)" \
  "$(SWEEP_ERR=$'millwright: no status from the factory\nsecond line' ind status | grep '^f2')"
check "a refusal after another line is still a refusal" "f2 unreadable | refused: industry-mcp: factory_status: the MCP server refused the request: 403" \
  "$(SWEEP_ERR=$'warning: x\nindustry-mcp: factory_status: the MCP server refused the request: 403' ind status | grep '^f2')"
check "an unanswered factory is not recorded as swept" 2 \
  "$(sqlite3 "$MW_MEMORY" "select count(*) from observations where key = 'sweep' and factory = 'f2'")"
ind status >/dev/null
check "one factory read is a sweep that ran" 0 $?
mv "$STUB/f1.sweep" "$STUB/f1.sweep.kept"
out=$(ind status 2>"$tmp/ind.err")
check "every factory unreadable exits 1" 1 $?
check "and each is named" "f1 unreadable|f2 unreadable" "$(cut -d' ' -f1,2 <<<"$out" | tr '\n' '|' | sed 's/|$//')"
check "and it says none was read" 1 "$(grep -c 'no factory of i1 was read' "$tmp/ind.err")"
mv "$STUB/f1.sweep.kept" "$STUB/f1.sweep"
# Read from the health page after the MCP server refused: no stops are seen,
# so the sweep is said and not recorded.
printf 'source health-page (mcp refused: 401)\nhealth pass Working on #7.\nfree 0\nwaiting 1\nqueued 3\n' >"$STUB/f2.sweep"
check "a sweep from the health page says the stops were not read" \
  "f2 ok | free 0, queued 3; stops not read, health-page (mcp refused: 401)" "$(ind status | grep '^f2')"
check "and is not recorded as swept" 2 \
  "$(sqlite3 "$MW_MEMORY" "select count(*) from observations where key = 'sweep' and factory = 'f2'")"
rm "$STUB/f2.sweep"
echo 'MW_TRAITS="shape=blob"' >>"$tmp/.config/millwright/f3.env"
out=$(ind status 2>/dev/null)
check "a broken settings file exits 78" 78 $?
check "and the rest are still swept" 2 "$(wc -l <<<"$out")"
sed -i '$d' "$tmp/.config/millwright/f3.env"
printf 'health pass\nfree 0\nqueued 1\nstopped 12 2099-01-01T00:00:00Z\nstopped 14 2099-01-01T00:00:00Z\n' >"$STUB/f1.sweep"
echo 'MW_RESERVED="12"' >>"$tmp/.config/millwright/f1.env"
check "a stop on a reserved issue is not a park" "f1 park | free 0, queued 1; stopped #14" "$(ind status | grep '^f1')"
check "nor one a person holds on GitHub" "f1 ok | free 0, queued 1" "$(HELD_LIST=14 ind status | grep '^f1')"
check "a stop whose hold was not read is a park" "f1 park | free 0, queued 1; stopped #14" "$(HELD_RC=2 ind status | grep '^f1')"
aid=$(MW_FACTORY=f1 "$here/mw-mem" ask add 14 "split it?")
check "a stop an open ask holds is not a park" "f1 ok | free 0, queued 1" "$(ind status | grep '^f1')"
sed -i '$d' "$tmp/.config/millwright/f1.env"
MW_FACTORY='' ind status >/dev/null 2>&1
check "industry status with no factory or industry exits 78" 78 $?
ind >/dev/null 2>&1
check "industry without a verb exits 64" 64 $?
# The disk: under the floor is a reason, and every reading is recorded.
printf 'health pass\nfree 0\nqueued 1\ndisk / 1073741824 107374182400 32212254720\n' >"$STUB/f1.sweep"
printf 'health pass\nfree 0\nqueued 1\ndisk /srv 53687091200 107374182400 32212254720\ndisk unknown\n' >"$STUB/f2.sweep"
out=$(ind status)
check "a file system under the floor: disk" "f1 disk | free 0, queued 1; disk / 1.0 GiB free, floor 30" "$(grep '^f1' <<<"$out")"
check "above the floor, and a reading missing: named, no reason" "f2 ok | free 0, queued 1; disk unknown" "$(grep '^f2' <<<"$out")"
check "the sweep records the disk" "/=1073741824" \
  "$(sqlite3 "$MW_MEMORY" "select value from observations where key = 'disk' and factory = 'f1' order by at desc limit 1")"
check "an unreadable disk records nothing but what was read" "/srv=53687091200" \
  "$(sqlite3 "$MW_MEMORY" "select value from observations where key = 'disk' and factory = 'f2' order by at desc limit 1")"
# Abandoned work: what factory stale names, less the reserved and the asked,
# and asks as old.
printf 'health pass\nfree 0\nqueued 1\n' >"$STUB/f1.sweep"
printf '%s\n' 'stale issue #21 last=2026-01-01T00:00:00Z by=o for=1d0h mw=- t' \
  'stale pull #40 issue=22 last=2026-01-01T00:00:00Z by=o for=1d0h mw=- draft=yes conflict=yes also=- takeover=yes t' \
  'stale issue #14 last=2026-01-01T00:00:00Z by=o for=1d0h mw=- held by an ask' \
  'stale issue #23 last=2026-01-01T00:00:00Z by=o for=1d0h mw=2026-01-01T05:00:00Z acted on' >"$STUB/f1.stale"
check "a stale ticket: stale, less one the millwright acted on since" "f1 stale | free 0, queued 1; stale #21 #40" "$(ind status | grep '^f1')"
echo 'MW_RESERVED="22"' >>"$tmp/.config/millwright/f1.env"
check "a pull request of a reserved issue is not stale work" "f1 stale | free 0, queued 1; stale #21" "$(ind status | grep '^f1')"
sed -i '$d' "$tmp/.config/millwright/f1.env"
sqlite3 "$MW_MEMORY" "update asks set at = '2026-01-01T00:00:00Z' where issue = 14"
check "an ask older than the hours is stale too" "f1 stale | free 0, queued 1; stale #21 #40 ask#$aid" "$(ind status | grep '^f1')"
check "and mw-mem lists it" "$aid	2026-01-01T00:00	14	split it?	" "$(MW_FACTORY=f1 "$here/mw-mem" ask stale)"
check "a younger ask is not stale" "" "$(MW_FACTORY=f1 MW_STALE_HOURS=720 "$here/mw-mem" ask stale | grep -v 2026-01 || true)"
rm "$STUB/f1.stale"
check "no stale ticket: the old ask alone" "f1 stale | free 0, queued 1; stale ask#$aid" "$(ind status | grep '^f1')"
check "stale unread: named" 1 "$(STALE_RC=2 ind status 2>/dev/null | grep -c '^f1 .*; stale unknown (exit 2)')"
echo 'MW_STALE_HOURS=0' >>"$tmp/.config/millwright/f1.env"
MW_FACTORY=f1 "$here/mw-mem" ask open >/dev/null 2>&1
check "MW_STALE_HOURS of 0 exits 78" 78 $?
sed -i '$d' "$tmp/.config/millwright/f1.env"
echo 'MW_MERGE_HOURS=0' >>"$tmp/.config/millwright/f1.env"
MW_FACTORY=f1 "$here/mw-mem" ask open >/dev/null 2>&1
check "MW_MERGE_HOURS of 0 exits 78" 78 $?
echo 'MW_MERGE_HOURS=721' >>"$tmp/.config/millwright/f1.env"
MW_FACTORY=f1 "$here/mw-mem" ask open >/dev/null 2>&1
check "MW_MERGE_HOURS of 721 exits 78" 78 $?
sed -i '$d' "$tmp/.config/millwright/f1.env"
sed -i '$d' "$tmp/.config/millwright/f1.env"
# Blocked on merges: the line waits on people's merges, so feeding it more
# only parks another pull request. The counts come from the sweep's own lines;
# what they mean has Rust tests (crates/millwright/tests/merge.rs).
# These checks read only the sweep's merge lines, so nothing is left waiting
# here: an ask the earlier checks kept open is answered first, or its age puts
# it in the stale window and every line below says `stale` for a reason it
# never tested.
for id in $(MW_FACTORY=f1 "$here/mw-mem" ask open | awk -F'\t' '{ print $1 }'); do
  MW_FACTORY=f1 "$here/mw-mem" ask answer "$id" "answered by the checks above" >/dev/null
done
printf 'health pass\nfree 0\nqueued 1\nmerges waiting 3 41,42,43\nmerges merged 0 -\nmerges left 0 -\n' >"$STUB/f1.sweep"
check "waiting PRs at least the queue, nothing merged: merges" \
  "f1 merges | free 0, queued 1; 3 wait for a merge, none in the window" "$(ind status | grep '^f1')"
printf 'health pass\nfree 0\nqueued 4\nmerges waiting 3 41,42,43\nmerges merged 0 -\nmerges left 0 -\n' >"$STUB/f1.sweep"
check "a queue longer than the wait is not a blocked line: ok" \
  "f1 ok | free 0, queued 4" "$(ind status | grep '^f1')"
printf 'health pass\nfree 0\nqueued 1\nmerges waiting 3 41,42,43\nmerges merged 1 44\nmerges left 0 -\n' >"$STUB/f1.sweep"
check "one merge within the window opens the line again: ok" \
  "f1 ok | free 0, queued 1" "$(ind status | grep '^f1')"
printf 'health pass\nfree 0\nqueued 1\nmerges waiting 0 -\nmerges merged 0 -\nmerges left 0 -\n' >"$STUB/f1.sweep"
check "nothing waiting: ok, and no reason" "f1 ok | free 0, queued 1" "$(ind status | grep '^f1')"
printf 'health pass\nfree 1\nqueued 0\nmerges waiting 3 41,42,43\nmerges merged 0 -\nmerges left 0 -\n' >"$STUB/f1.sweep"
check "an empty queue is no queue to block: idle, and no merges reason" \
  "f1 idle | free 1, queued 0" "$(ind status | grep '^f1')"
printf 'health pass\nfree 0\nqueued 1\nmerges unknown\n' >"$STUB/f1.sweep"
check "an adapter that named the read and could not make it: named, no reason" \
  "f1 ok | free 0, queued 1; merges unknown" "$(ind status | grep '^f1')"
printf 'health pass\nfree 0\nqueued 1\n' >"$STUB/f1.sweep"
check "a sweep with no merge line is not read as a blocked line" \
  "f1 ok | free 0, queued 1" "$(ind status | grep '^f1')"
sed -i '$d' "$tmp/.config/millwright/f1.env"
echo 'MW_STALE_HOURS=721' >>"$tmp/.config/millwright/f1.env"
MW_FACTORY=f1 "$here/mw-mem" ask open >/dev/null 2>&1
check "MW_STALE_HOURS past a month exits 78" 78 $?
sed -i '$d' "$tmp/.config/millwright/f1.env"
echo 'MW_MILLWRIGHT_LOGIN="a b"' >>"$tmp/.config/millwright/f1.env"
MW_FACTORY=f1 "$here/mw-mem" ask open >/dev/null 2>&1
check "a malformed MW_MILLWRIGHT_LOGIN exits 78" 78 $?
sed -i '$d' "$tmp/.config/millwright/f1.env"

unset MW_FACTORY_CMD

# The probe itself, on a scratch home: df and du are real, docker is absent.
mkdir -p "$tmp/phome/tehas/work/p-1/target" "$tmp/nodocker"
head -c 200000 /dev/zero >"$tmp/phome/tehas/work/p-1/target/big"
printf '#!/bin/sh\nexit 1\n' >"$tmp/nodocker/docker"
chmod +x "$tmp/nodocker/docker"
probe=$(cd "$here/../adapters/tehas" && pwd)/disk-probe.sh
brief=$(PATH=$tmp/nodocker:$PATH bash "$probe" "$tmp/phome" brief)
check "the brief read is one file system, in bytes" 1 "$(grep -c '^fs .*/tehas [0-9]* [0-9]* /' <<<"$brief")"
check "and says nothing of places" 0 "$(grep -c '^place' <<<"$brief")"
full=$(PATH=$tmp/nodocker:$PATH bash "$probe" "$tmp/phome" full)
check "the full read names the build output" 1 "$(grep -c '^place [0-9]* .*/work/p-1/target$' <<<"$full")"
check "a docker that does not answer is cut, not a failure" "cut docker system df|cut docker ps" \
  "$(grep '^cut' <<<"$full" | tr '\n' '|' | sed 's/|$//')"
PATH=$tmp/nodocker:$PATH bash "$probe" "$tmp/no-such-home" brief >/dev/null 2>&1
check "no file system read exits 1" 1 $?

# The floor is a size; anything else stops, before a factory is touched.
for good in 30g 800m; do
  printf 'MW_INDUSTRY=i1\nMW_FACTORY=fl\nMW_REPO=o/r\nMW_ADAPTER=tehas\nMW_DISK_FLOOR=%s\n' "$good" >"$tmp/other/fl.env"
  (MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/fl.env; . "$here/mw-env.sh"; mw_load)
  check "MW_DISK_FLOOR=$good loads" 0 $?
done
check "20g is its bytes" 21474836480 "$(
  printf 'MW_INDUSTRY=i1\nMW_FACTORY=fl\nMW_REPO=o/r\nMW_ADAPTER=tehas\nMW_DISK_FLOOR=20g\n' >"$tmp/other/fl.env"
  MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/fl.env; . "$here/mw-env.sh"; mw_load; echo "$MW_DISK_FLOOR_BYTES")"
for bad in lots 30 30t g 3g0 -1g; do
  printf 'MW_INDUSTRY=i1\nMW_FACTORY=fl\nMW_REPO=o/r\nMW_ADAPTER=tehas\nMW_DISK_FLOOR=%s\n' "$bad" >"$tmp/other/fl.env"
  (MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/fl.env; . "$here/mw-env.sh"; mw_load) 2>/dev/null
  check "MW_DISK_FLOOR=$bad exits 78" 78 $?
done

# The tehas adapter's sweep form, against stub ssh and gh.
printf 'MW_INDUSTRY=i1\nMW_FACTORY=t1\nMW_REPO=o/r\nMW_ADAPTER=tehas\nMW_SSH_HOST=h\nMW_SSH_USER=u\n' >"$tmp/other/t1.env"
cat >"$tmp/bin/ssh" <<'SH'
#!/usr/bin/env bash
# The host's own grep, byte and all: a log whose bytes are not text names no
# line and says "binary file matches", unless the read asked for them as text,
# which is grep's -a. The adapter's command reaches ssh as its last argument,
# with the factory's settings in front of it, so the stub takes it from there,
# puts the log under the home it hands back, and lets grep decide.
case "$*" in
  *"tehas history"*) cat "$SSH_HISTORY" 2>/dev/null ;;
  *dispatch.log*)
    cmd=
    for a in "$@"; do case "$a" in *dispatch.log*) cmd=$a ;; esac; done
    cmd=${cmd#*; }
    eval "${cmd//\/$SSH_HOME}" ;;
  *) cat "$SSH_OUT" ;;
esac
SH
chmod +x "$tmp/bin/ssh"
# The reads open ~/tehas/logs/dispatch.log, so that is the file the cases fill.
mkdir -p "$tmp/tehas/logs"
export SSH_HOME=$tmp SSH_LOG=$tmp/tehas/logs/dispatch.log
export SSH_OUT=$tmp/ssh.out GH_GRAPHQL=$tmp/graphql.json GH_OPEN=$tmp/open.txt
# Ready issues 7, 8 and 9: the last poll held 7 and 8; 9 was held by an
# older poll only.
printf '7\n8\n9\n' >"$GH_OPEN"
printf '%s\n' '2026-01-01T09:00:00Z skip #9: a planning session is open on it' \
  '2026-01-01T10:00:00Z skip #7: a planning session is open on it' \
  '2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open' >"$SSH_LOG"
# No non-text byte in the log until the two cases below put one in it.
echo '{"api":1,"stale":false,"state":"warn","reasons":["a","b"],"demand":{"waiting":1},"room":{"cycles":3,"slice":2}}' >"$SSH_OUT"
echo '{"data":{"search":{"nodes":[{"number":5,"updatedAt":"U","timelineItems":{"nodes":[
  {"createdAt":"T1","label":{"name":"needs-human-attention"}},{"createdAt":"T2","label":{"name":"other"}}]}},
  {"number":6,"updatedAt":"U6","timelineItems":{"nodes":[]}}]}}}' >"$GH_GRAPHQL"
sw() { MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" status --sweep; }
check "the tehas sweep: health, the tightest room, demand, stops" \
  "health warn a; b|free 2|waiting 1|queued 1|stopped 5 T1|stopped 6 U6|disk unknown" "$(sw | tr '\n' '|' | sed 's/|$//')"
echo '{"api":1,"stale":true,"state":"pass","reasons":[],"demand":null,"room":null}' >"$SSH_OUT"
: >"$GH_OPEN"
check "a stale factory with no room: health stale, free 0" "health stale|free 0|waiting 0|queued 0|disk unknown" \
  "$(sw | grep -v stopped | tr '\n' '|' | sed 's/|$//')"
: >"$SSH_OUT"
sw >/dev/null 2>&1
check "no status from the host fails" 1 $?
echo '{"api":1,"stale":false,"state":"pass","reasons":[],"demand":{"waiting":1},"room":{"cycles":3,"slice":1,"refreshes":1}}' >"$SSH_OUT"
echo '{"data":{"search":{"nodes":[{"number":5,"updatedAt":"U","closedByPullRequestsReferences":{"totalCount":1},"timelineItems":{"nodes":[]}},
  {"number":6,"updatedAt":"U6","closedByPullRequestsReferences":{"totalCount":0},"timelineItems":{"nodes":[]}}]}}}' >"$GH_GRAPHQL"
out=$(sw)
check "the slot the refresh lane keeps is not free" "free 0" "$(grep '^free' <<<"$out")"
check "an issue in review is not stopped" "stopped 6 U6" "$(grep '^stopped' <<<"$out" | tr '\n' '|' | sed 's/|$//')"
# A start the factory refused before any step: issue 6's newest work run.
# Issue 5's newest run reached a step, and a refused planning turn is not a
# work run, so neither says refused.
export SSH_HISTORY=$tmp/history.json
echo '{"api":1,"cycles":[{"kind":"work","issue":6,"outcome":"parked","step":"develop"},
  {"kind":"work","issue":6,"status":78,"outcome":"refused"},{"kind":"plan","issue":5,"outcome":"refused"},
  {"kind":"work","issue":5,"outcome":"refused","step":"review"}]}' >"$SSH_HISTORY"
echo '{"data":{"search":{"nodes":[{"number":5,"updatedAt":"U5","timelineItems":{"nodes":[]}},
  {"number":6,"updatedAt":"U6","timelineItems":{"nodes":[]}}]}}}' >"$GH_GRAPHQL"
out=$(sw)
check "a refused start says refused" "stopped 5 U5|stopped 6 U6 refused" "$(grep '^stopped' <<<"$out" | tr '\n' '|' | sed 's/|$//')"
check "scripts/industry reads the issue of a refused stop" "6" "$(awk '$1 == "stopped" && $3 > "T" { print $2 }' <<<"$(grep refused <<<"$out")")"
echo '{"api":1,"cycles":[{"kind":"work","issue":6,"outcome":"refused"},{"kind":"work","issue":6,"outcome":"parked","step":"develop"}]}' >"$SSH_HISTORY"
check "a refusal before a later run is not the stop" "stopped 5 U5|stopped 6 U6" "$(sw | grep '^stopped' | tr '\n' '|' | sed 's/|$//')"
: >"$SSH_HISTORY"
check "an unreadable history leaves the stops plain" "stopped 5 U5|stopped 6 U6" "$(sw | grep '^stopped' | tr '\n' '|' | sed 's/|$//')"
rm -f "$SSH_HISTORY"
# The log of the cases above again, so that the byte below is the only one in
# the log the two cases now read.
printf '%s\n' '2026-01-01T09:00:00Z skip #9: a planning session is open on it' \
  '2026-01-01T10:00:00Z skip #7: a planning session is open on it' \
  '2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open' >"$SSH_LOG"

# The same read, on a log that holds a non-text byte, which is what the factory
# host's dispatcher left behind on 2026-11-01: bytes in the line it wrote, and
# a line below it that starts with no timestamp. A byte makes grep read the
# whole file as binary, so the read must ask for the bytes as text, with -a.
# Without it grep names no line at all: the poll is missed, and the issues it
# holds count as queued. The three ready issues are 7 and 8, which the newest
# poll holds, and 11, which no poll does: the count is 1 with -a and 3 without.
{
  printf '%s\n' '2026-01-01T09:58:00Z skip #9: a planning session is open on it'
  printf 'a non-text line\0the dispatcher wrote\n'
  printf '%s\n' '2026-01-01T10:00:00Z skip #7: a planning session is open on it'
  printf '%s\n' '2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open'
} >"$SSH_LOG"
# A healthy factory, and no issue in review.
echo '{"api":1,"stale":false,"state":"pass","reasons":[],"demand":{"waiting":1},"room":{"cycles":3,"slice":2}}' >"$SSH_OUT"
echo '{"data":{"search":{"nodes":[]}}}' >"$GH_GRAPHQL"
printf '7\n8\n11\n' >"$GH_OPEN"
out=$(sw)
check "the sweep counts held from a log with a byte in it" "queued 1" "$(grep '^queued' <<<"$out")"
check "the sweep makes no merge line where no read was attempted" "" "$(grep '^merges' <<<"$out")"
# The same sweep with industry-millwright on PATH and the factory's login set:
# the lines a pass reads the rule of "Feed the line" from. The stub prints the
# counts as the binary does; what they mean has Rust tests (tests/merge.rs).
cat >"$tmp/bin/industry-millwright" <<'SH'
#!/usr/bin/env bash
[ "${1:-}" = mem ] && exec "$MW_REAL" "$@"
[ "${1:-}" = merges ] || exit 0
[ -r "$MERGES_OUT" ] && cat "$MERGES_OUT"
exit "${MERGES_RC:-0}"
SH
chmod +x "$tmp/bin/industry-millwright"
export MERGES_OUT=$tmp/merges.out
printf 'MW_FACTORY_LOGIN=f-bot[bot]\n' >>"$tmp/other/t1.env"
printf 'waiting 3 41,42,43\nmerged 0 -\nleft 0 -\nmerge #41 issue=7 mergeable=yes draft=no url=u t\n' >"$MERGES_OUT"
out=$(sw)
check "the sweep carries the merge counts the rule reads" \
  "merges waiting 3|merges merged 0|merges left 0" "$(grep '^merges' <<<"$out" | tr '\n' '|' | sed 's/|$//')"
check "and they are the last lines, after the shared ones" \
  "health pass|free 2|waiting 1|queued 1|disk unknown|merges waiting 3|merges merged 0|merges left 0" \
  "$(tr '\n' '|' <<<"$out" | sed 's/|$//')"
check "a merge read that fails prints no line, not a zero" "" "$(MERGES_RC=2 sw | grep '^merges')"
printf 'waiting 0 -\nmerged 2 44,45\nleft 0 -\n' >"$MERGES_OUT"
check "a line that merged within the window reads as it is" "merges merged 2" "$(sw | grep '^merges merged')"
rm -f "$MERGES_OUT"
check "no answer at all prints no line" "" "$(sw | grep '^merges')"
grep -v '^MW_FACTORY_LOGIN=' "$tmp/other/t1.env" >"$tmp/other/t5.env"
check "the sweep without the factory's login makes no merge line" "" \
  "$(MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t5.env "$here/factory" status --sweep | grep '^merges')"
printf 'MW_FACTORY_LOGIN=f-bot[bot]\n' >>"$tmp/other/t1.env"

# Decisions, on a log whose byte sits before the lines a pass must see: the
# newest decision is the line the host's grep must still give.
{
  printf 'a non-text line\0the dispatcher wrote\n'
  printf '%s\n' '2026-01-01T10:00:00Z skip #7: held by a planning session'
  printf '%s\n' '2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open'
  printf '%s\n' '2026-01-01T10:00:04Z done #9: the newest decision'
} >"$SSH_LOG"
# The host answers a decisions read with grep on that log, so the byte is felt
# the way the factory feels it.
bdec() { MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" decisions "$@"; }
out=$(bdec)
check "decisions prints the lines after the byte" 3 "$(grep -c 'T10:00:0' <<<"$out")"
check "and the newest line is there" "2026-01-01T10:00:04Z done #9: the newest decision" "$(tail -1 <<<"$out")"
out=$(bdec 2)
check "decisions takes its number past the byte" \
  "2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open|2026-01-01T10:00:04Z done #9: the newest decision" \
  "$(printf '%s' "$out" | tr '\n' '|')"
printf '%s\n' '2026-01-01T09:00:00Z skip #9: a planning session is open on it' \
  '2026-01-01T10:00:00Z skip #7: a planning session is open on it' \
  '2026-01-01T10:00:02Z wait #8: tehas:blocked holds it: #3 is open' >"$SSH_LOG"

# The reach and the grant: two settings of the local file, each one of two
# words. The tehas adapter's MCP way in, against a stub industry-mcp that
# records its arguments.
m1() { printf '%s\n' MW_INDUSTRY=i1 MW_FACTORY=m1 MW_REPO=o/r MW_ADAPTER=tehas "$@" >"$tmp/other/m1.env"; }
# With the SSH settings, so the refusal is the setting's and nothing else.
m1 MW_SSH_HOST=h MW_SSH_USER=u MW_REACH=nope
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/factory" status >/dev/null 2>&1
check "MW_REACH=nope exits 78" 78 $?
m1 MW_SSH_HOST=h MW_SSH_USER=u MW_GRANT=nope
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/factory" status >/dev/null 2>&1
check "MW_GRANT=nope exits 78" 78 $?
for bad in 2 yes on; do
  m1 MW_SSH_HOST=h MW_SSH_USER=u MW_FEED="$bad"
  MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/factory" status >/dev/null 2>&1
  check "MW_FEED=$bad exits 78" 78 $?
done
m1 MW_SSH_HOST=h MW_SSH_USER=u
feed() { (unset MW_FACTORY; . "$here/mw-env.sh"; MW_FACTORY_FILE=$tmp/other/m1.env mw_load && echo "ok ${MW_FEED:-unset}"); }
check "MW_FEED may be unset" "ok unset" "$(unset MW_FEED; feed 2>/dev/null)"
check "MW_FEED=0 loads" "ok 0" "$(MW_FEED=0 feed 2>/dev/null)"
check "MW_FEED=1 loads" "ok 1" "$(MW_FEED=1 feed 2>/dev/null)"
MW_FEED=2 feed >/dev/null 2>&1
check "MW_FEED=2 from the chat's environment exits 78" 78 $?
cat >"$tmp/bin/industry-mcp" <<'SH'
#!/usr/bin/env bash
echo "$*" >>"$MCP_LOG"
[ -z "${MCP_ENV_LOG:-}" ] || echo "${MW_MCP_URL:-} ${MW_MCP_KEY_FILE:-}" >>"$MCP_ENV_LOG"
case "$1" in
  events) exit "${MCP_EVENTS_RC:-69}" ;;
  call) [ "${MCP_CALL_RC:-0}" -eq 0 ] || exit "$MCP_CALL_RC"; echo "mcp $*" ;;
  status-sweep)
    [ "${MCP_SWEEP_RC:-0}" -eq 0 ] || exit "$MCP_SWEEP_RC"
    # The refusal as industry-mcp writes it, and a factory's answer.
    if [ -n "${MCP_REFUSE:-}" ]; then
      echo "industry-mcp: factory_status: the MCP server refused the request: $MCP_REFUSE (MW_MCP_URL $MW_MCP_URL, MW_MCP_KEY_FILE ${MW_MCP_KEY_FILE##*/})" >&2
      exit 1
    fi
    if [ -n "${MCP_SWEEP:-}" ]; then printf '%s\n' "$MCP_SWEEP"; else echo "mcp $*"; fi ;;
  *) echo "mcp $*" ;;
esac
SH
chmod +x "$tmp/bin/industry-mcp"
export MCP_LOG=$tmp/mcp.log
mf() { MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/factory" "$@"; }
# A missing MCP setting is a setting error, from every verb: follow too, which
# would otherwise read it as the event stream ending.
echo key >"$tmp/mcp.key"
: >"$MCP_LOG"
for v in status follow; do
  m1 MW_REACH=mcp MW_MCP_KEY_FILE="$tmp/mcp.key"
  mf $v >/dev/null 2>&1
  check "mcp reach without MW_MCP_URL: $v exits 78" 78 $?
  m1 MW_REACH=mcp MW_MCP_URL=http://f
  mf $v >/dev/null 2>&1
  check "mcp reach without MW_MCP_KEY_FILE: $v exits 78" 78 $?
  m1 MW_REACH=mcp MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/no.key"
  mf $v >/dev/null 2>&1
  check "mcp reach with an unreadable key file: $v exits 78" 78 $?
done
# Nothing ran: the settings stopped each verb first.
check "and industry-mcp was not run" 0 "$(wc -l <"$MCP_LOG")"
# No SSH settings: the MCP way in does not need them.
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key"
: >"$MCP_LOG"
check "mcp reach: status goes through industry-mcp" "mcp status" "$(mf status 2>&1)"
check "mcp reach: status --json asks for the whole object" "mcp status --json" "$(mf status --json 2>&1)"
mf status --full >/dev/null 2>&1
check "mcp reach: status with another argument exits 64" 64 $?
check "mcp reach: the sweep goes through industry-mcp" "mcp status-sweep" "$(mf status --sweep 2>&1)"
check "mcp reach: history of an issue" "mcp history --issue 12" "$(mf history 12 2>&1)"
check "mcp reach: history" "mcp history" "$(mf history 2>&1)"
mf history x >/dev/null 2>&1
check "mcp reach: a bad issue exits 64" 64 $?
check "and only industry-mcp was run" "status|status --json|status-sweep|history --issue 12|history" \
  "$(tr '\n' '|' <"$MCP_LOG" | sed 's/|$//')"
# The chat exports its own factory's MCP pair, and a session loads the others
# with it still set. Each read goes to the loaded factory's URL with that
# factory's own key file, taken from beside the inherited one, or stops with
# 78: the inherited pair is never sent.
mkdir -p "$tmp/secrets"
echo key-m1 >"$tmp/secrets/INDUSTRY_MCP_KEY_M1"
echo key-other >"$tmp/secrets/INDUSTRY_MCP_KEY_OTHER_F"
export MCP_ENV_LOG=$tmp/mcp-env.log
inherited() { MW_MCP_URL=http://other MW_MCP_KEY_FILE="$tmp/secrets/INDUSTRY_MCP_KEY_OTHER_F" mf "$@"; }
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://m1
: >"$MCP_ENV_LOG"
inherited status >/dev/null 2>&1
check "another factory's inherited pair: status dials this factory with its own key" \
  "http://m1 $tmp/secrets/INDUSTRY_MCP_KEY_M1" "$(cat "$MCP_ENV_LOG")"
m1 MW_REACH=mcp MW_GRANT=millwright
: >"$MCP_ENV_LOG"
inherited status >/dev/null 2>&1
check "another factory's inherited pair and no URL of its own: status exits 78" 78 $?
check "and nothing was sent" "" "$(cat "$MCP_ENV_LOG")"
# The pair the chat exports for the factory it was started for is that
# factory's own, and is used as it is.
: >"$MCP_ENV_LOG"
MW_MCP_URL=http://m1 MW_MCP_KEY_FILE="$tmp/secrets/INDUSTRY_MCP_KEY_M1" mf status >/dev/null 2>&1
check "this factory's own inherited pair is used" \
  "http://m1 $tmp/secrets/INDUSTRY_MCP_KEY_M1" "$(cat "$MCP_ENV_LOG")"
# A URL of one factory and a key file of another stop at the load, before the
# request: the server would answer with the caller's name attached.
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://m1 MW_MCP_KEY_FILE="$tmp/secrets/INDUSTRY_MCP_KEY_OTHER_F"
: >"$MCP_ENV_LOG"
out=$(mf status 2>&1)
check "a key file of another factory exits 78" 78 $?
check "and names the URL's factory and the key file's basename only" \
  "millwright: MW_MCP_URL is for m1, but MW_MCP_KEY_FILE INDUSTRY_MCP_KEY_OTHER_F is another factory's key; nothing sent" "$out"
check "and nothing was sent" "" "$(cat "$MCP_ENV_LOG")"
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://m1 MW_MCP_KEY_FILE="$tmp/other/other-f.mcp-key"
mf status >/dev/null 2>&1
check "a <factory>.mcp-key of another factory exits 78" 78 $?
# A pair that agrees is sent, so the refusal cannot fire on a correct one.
for k in "$tmp/secrets/INDUSTRY_MCP_KEY_M1" "$tmp/mcp.key"; do
  m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://m1 MW_MCP_KEY_FILE="$k"
  : >"$MCP_ENV_LOG"
  mf status >/dev/null 2>&1
  check "a key file that agrees, ${k##*/}: status is sent" "0 http://m1 $k" "$? $(cat "$MCP_ENV_LOG")"
done
# The sweep through the adapter itself, with the chat's environment: another
# factory's pair exported, which the sweep clears for each factory. A read
# that gives no status says why in the sweep's own line.
mkdir -p "$tmp/sweep-mcp"
w1() { printf '%s\n' MW_INDUSTRY=i9 MW_FACTORY=w1 MW_REPO=o/r MW_ADAPTER=tehas MW_REACH=mcp "$@" >"$tmp/sweep-mcp/w1.env"; }
sweep() {
  MW_FACTORY='' MW_CONFIG_DIR=$tmp/sweep-mcp MW_FACTORY_CMD=$here/factory \
    MW_MCP_URL=http://other MW_MCP_KEY_FILE="$tmp/secrets/INDUSTRY_MCP_KEY_OTHER_F" "$here/industry" status i9 2>/dev/null
}
w1 MW_MCP_URL=http://w1
check "a sweep the adapter stops for a missing setting says which" \
  "w1 unreadable | no status (exit 78: MW_REACH=mcp needs MW_MCP_KEY_FILE)" "$(sweep)"
echo key-w1 >"$tmp/secrets/INDUSTRY_MCP_KEY_W1"
w1 MW_MCP_URL=http://w1 MW_MCP_KEY_FILE="$tmp/secrets/INDUSTRY_MCP_KEY_W1"
out=$(MCP_REFUSE=401 sweep)
check "a sweep the server refuses: unreadable with the reason" \
  "w1 unreadable | refused: industry-mcp: factory_status: the MCP server refused the request: 401 (MW_MCP_URL http://w1, MW_MCP_KEY_FILE INDUSTRY_MCP_KEY_W1)" "$out"
check "and not no status" 0 "$(grep -c 'no status' <<<"$out")"
check "a refused factory is not recorded as swept" 0 \
  "$(sqlite3 "$MW_MEMORY" "select count(*) from observations where key = 'sweep' and factory = 'w1'")"
out=$(MCP_SWEEP=$'health pass\nfree 1\nqueued 2' sweep)
check "a sweep of a factory that answers is as before" "w1 ok | free 1, queued 2" "${out%%;*}"
check "and is recorded as swept" 1 \
  "$(sqlite3 "$MW_MEMORY" "select count(*) from observations where key = 'sweep' and factory = 'w1'")"
unset MCP_ENV_LOG
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key"
# The disk goes through the gate: the probe is on the machine, and the read-only
# server has no tool for it.
for v in disk "clean --dry-run"; do
  # shellcheck disable=SC2086  # the verb and its argument
  mf $v >/dev/null 2>&1
  check "mcp reach without a gate: $v exits 69" 69 $?
done
cat >"$tmp/bin/ssh" <<'SH'
#!/usr/bin/env bash
echo "$*" >>"$GATE_LOG"
case "$*" in
  *'factory disk'*) printf 'fs /home/u/tehas 1000 9000 /\nfs /var/lib/docker 1000 9000 /\nfs /srv 2000 9000 /srv\n' ;;
  *'factory clean'*) printf 'freed 5 bytes\n'; exit "${GATE_RC:-0}" ;;
esac
SH
export GATE_LOG=$tmp/gate.log
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key" MW_GATE=gate
: >"$GATE_LOG"
check "mcp reach: disk asks the gate, whole" "fs /srv 2000 9000 /srv" "$(mf disk --full | tail -1)"
check "the gate's request has no trailing space" "gate factory disk m1 --full" "$(cat "$GATE_LOG")"
: >"$GATE_LOG"
check "mcp reach: clean asks the gate" "freed 5 bytes" "$(mf clean)"
check "the bare request has no trailing space" "gate factory clean m1" "$(cat "$GATE_LOG")"
GATE_RC=3 mf clean >/dev/null
check "the cleaner's exit comes back" 3 $?
mf clean --force >/dev/null 2>&1
check "mcp reach: an argument the gate would refuse exits 64" 64 $?
check "the sweep adds the disk, one line a file system, at the default floor" \
  "mcp status-sweep|disk / 1000 9000 32212254720|disk /srv 2000 9000 32212254720" \
  "$(mf status --sweep | tr '\n' '|' | sed 's/|$//')"
# The hold note comes from the gate, beside the sweep, and a factory that
# answers nothing else is still held.
cat >"$tmp/bin/ssh" <<'SH'
#!/usr/bin/env bash
echo "$*" >>"$GATE_LOG"
case "$*" in
  *'factory hold'*) printf 'held stopped since 2026-11-01T10:00:00Z by tehas: down for the move\n' ;;
  *'factory disk'*) printf 'fs /srv 2000 9000 /srv\n' ;;
esac
SH
: >"$GATE_LOG"
check "the sweep adds the gate's hold note" \
  "mcp status-sweep|held stopped since 2026-11-01T10:00:00Z by tehas: down for the move|disk /srv 2000 9000 32212254720" \
  "$(mf status --sweep | tr '\n' '|' | sed 's/|$//')"
check "the note is asked for this factory" "gate factory hold m1" "$(head -1 "$GATE_LOG")"
out=$(MCP_SWEEP_RC=1 mf status --sweep)
check "a held factory that answers nothing else exits 0" 0 $?
check "and says only that it is held" "held stopped since 2026-11-01T10:00:00Z by tehas: down for the move" "$out"
cat >"$tmp/bin/ssh" <<'SH'
#!/usr/bin/env bash
case "$*" in
  *'factory hold'*) echo 'not held' ;;
esac
SH
MCP_SWEEP_RC=1 mf status --sweep >/dev/null
check "a factory not held that does not answer keeps its exit" 1 $?
check "and a note of not held adds no line" 0 "$(mf status --sweep | grep -c '^held')"
cat >"$tmp/bin/ssh" <<'SH'
#!/usr/bin/env bash
exit 255
SH
check "a gate that does not answer is an unknown disk" "disk unknown" "$(mf status --sweep | tail -1)"
check "and no hold" 0 "$(mf status --sweep | grep -c '^held')"
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key"
: >"$MCP_LOG"
check "mcp reach: decisions asks factory_decisions for the SSH path's 15" \
  'mcp call factory_decisions {"limit":15}' "$(mf decisions 2>&1)"
check "mcp reach: decisions takes its number" 'mcp call factory_decisions {"limit":40}' "$(mf decisions 40 2>&1)"
check "mcp reach: park-evidence asks factory_park for the issue" \
  'mcp call factory_park {"issue":12}' "$(mf park-evidence 12 2>&1)"
for v in "decisions 201" "decisions x" "park-evidence" "park-evidence 0"; do
  # shellcheck disable=SC2086  # the verb and its argument
  mf $v >/dev/null 2>&1
  check "mcp reach: $v exits 64" 64 $?
done
check "and nothing else was asked" 3 "$(wc -l <"$MCP_LOG")"
# A tehas that does not serve the tool: industry-mcp exits 69, and the verb says
# which tool it waits for.
for v in decisions "park-evidence 12"; do
  # shellcheck disable=SC2086  # the verb and its argument
  err=$(MCP_CALL_RC=69 mf $v 2>&1 >/dev/null)
  check "mcp reach: $v on a tehas without the tool exits 69" 69 $?
  check "and says what tehas lacks" 1 "$(grep -c 'not available over MCP until tehas has factory_' <<<"$err")"
done
MCP_CALL_RC=1 mf decisions >/dev/null 2>&1
check "mcp reach: a decisions read that fails is 1, not 69" 1 $?
err=$(mf eras 2>&1 >/dev/null)
check "mcp reach: eras exits 69" 69 $?
check "and says what tehas lacks" 1 "$(grep -c 'not available over MCP until tehas has factory_' <<<"$err")"
mf follow >/dev/null 2>&1
check "mcp reach: follow exits 69 until tehas has factory_events" 69 $?
MCP_LOG_BEFORE=$(wc -l <"$MCP_LOG")
MW_WATCHED=1 mf follow >/dev/null 2>"$tmp/follow.err"
check "in the chat follow exits 69" 69 $?
check "in the chat follow says why" 1 "$(grep -c 'the chat watches' "$tmp/follow.err")"
check "in the chat follow reads nothing" "$MCP_LOG_BEFORE" "$(wc -l <"$MCP_LOG")"
check "follow asked for events with a mark" 1 "$(grep -c '^events --mark .*m1.follow-mcp$' "$MCP_LOG")"
MCP_EVENTS_RC=78 mf follow >/dev/null 2>&1
check "mcp reach: a setting error mid-watch is 78, not the stream ending" 78 $?
MCP_EVENTS_RC=3 mf follow >/dev/null 2>&1
check "mcp reach: any other failure ends the stream" 1 $?
# A malformed poll interval would poll the server as fast as it answers.
: >"$MCP_LOG"
for bad in abc 0 00 1.5 -3; do
  m1 MW_REACH=mcp MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key" MW_FOLLOW_EVERY="$bad"
  MCP_EVENTS_RC=0 mf follow >/dev/null 2>&1
  check "mcp reach: MW_FOLLOW_EVERY=$bad exits 78" 78 $?
done
m1 MW_REACH=mcp MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key" MW_FOLLOW_EVERY=
MCP_EVENTS_RC=0 mf follow >/dev/null 2>&1
check "mcp reach: an empty MW_FOLLOW_EVERY exits 78" 78 $?
check "and industry-mcp was not asked for events" 0 "$(wc -l <"$MCP_LOG")"
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key"
printf '#!/usr/bin/env bash\necho "workshop $*"\n' >"$tmp/bin/industry-workshop"
chmod +x "$tmp/bin/industry-workshop"
check "queue hands a move to industry-workshop, with the factory" 'workshop queue m1 {"kind":"loose","issue":12,"at":1}' \
  "$(MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/queue" '{"kind":"loose","issue":12,"at":1}')"
check "queue with no move is the read, with the factory alone" "workshop queue m1" \
  "$(MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/queue")"
printf '#!/usr/bin/env bash\necho "{\\"order\\":1}"\n' >"$tmp/bin/industry-workshop"
cat >"$tmp/bin/industry-millwright" <<'SH'
#!/usr/bin/env bash
[ "${1:-}" = mem ] && exec "$MW_REAL" "$@"
echo "mw $* $(cat)"
SH
chmod +x "$tmp/bin/industry-millwright"
check "approvals pipes the queue to industry-millwright, with the repository and the record" \
  "mw approvals --repo o/r --record $tmp/approvals/i1/m1 {\"order\":1}" \
  "$(MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/approvals")"
"$here/approvals" extra >/dev/null 2>&1
check "approvals takes no argument" 64 $?
rm "$tmp/bin/industry-millwright"
PATH="$tmp/bin:/usr/bin:/bin" MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/approvals" >/dev/null 2>&1
check "approvals without industry-millwright exits 78" 78 $?
rm "$tmp/bin/industry-workshop" "$tmp/bin/industry-mcp"
# The old name is not looked for: workshop create pushes the skills and
# industry-workshop together (docs/plans/2026-11-07-workshop-rename.md).
printf '#!/usr/bin/env bash\necho "foreman $*"\n' >"$tmp/bin/industry-foreman"
chmod +x "$tmp/bin/industry-foreman"
PATH="$tmp/bin:/usr/bin:/bin" MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/m1.env "$here/queue" >"$tmp/queue.out" 2>/dev/null
check "queue with only industry-foreman on PATH exits 78" 78 $?
check "and industry-foreman was not run" "" "$(cat "$tmp/queue.out")"
rm "$tmp/bin/industry-foreman"
# A PATH without a cargo bin, where an installed industry-mcp may be.
PATH="$tmp/bin:/usr/bin:/bin" mf status >/dev/null 2>&1
check "mcp reach without industry-mcp exits 78" 78 $?

# The tehas adapter's chain, against a gh that answers each GraphQL read in
# turn from $tmp/chain.<n>.
cat >"$tmp/bin/gh" <<'SH'
#!/usr/bin/env bash
n=$(($(cat "$CHAIN_N" 2>/dev/null || echo 0) + 1)); echo "$n" >"$CHAIN_N"
cat "$CHAIN_DIR/chain.$n" 2>/dev/null
SH
export CHAIN_N=$tmp/chain.n CHAIN_DIR=$tmp
ch() { rm -f "$CHAIN_N"; MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" chain "$@"; }
printf '%s\n' '{"data":{"repository":{"issue":{"title":"E","body":"- one #11\n- two #12\ntext #99","subIssues":{"nodes":[]},"comments":{"nodes":[]}}}}}' >"$tmp/chain.1"
echo '{"data":{"repository":{
  "p11":{"number":11,"state":"CLOSED","title":"a","labels":{"nodes":[]},"comments":{"nodes":[]},"closedByPullRequestsReferences":{"nodes":[]}},
  "p12":{"number":12,"state":"OPEN","title":"b","labels":{"nodes":[{"name":"tehas:ready"},{"name":"tehas:blocked"},{"name":"tehas:next"}]},
    "comments":{"nodes":[{"body":"x <!-- tehas:blocked by=11,30 -->"}]},"closedByPullRequestsReferences":{"nodes":[]}}}}}' >"$tmp/chain.2"
echo '{"data":{"repository":{"b11":{"number":11,"state":"CLOSED"},"b30":{"number":30,"state":"MERGED"}}}}' >"$tmp/chain.3"
out=$(ch 10)
check "chain takes the parts from the body's list, not other text" "#11 #12" "$(grep -o '^#1[0-9]* ' <<<"$out" | grep -v '#10' | tr -d ' ' | tr '\n' ' ' | sed 's/ $//')"
check "a closed part is done" 1 "$(grep -c '^#11 done' <<<"$out")"
check "a part whose blockers closed or merged can start, and shows next" 1 "$(grep -c '^#12 can start \[next\]' <<<"$out")"
check "the head is the part that can start" "head: #12" "$(tail -1 <<<"$out" | sed 's/ $//')"
echo '{"data":{"repository":{"b11":{"number":11,"state":"CLOSED"},"b30":{"number":30,"state":"OPEN"}}}}' >"$tmp/chain.3"
check "an open blocker is named" 1 "$(ch 10 | grep -c '^#12 waits #30 (open)')"
echo '{"data":{"repository":{"issue":{"title":"E","body":"","subIssues":{"nodes":[{"number":12}]},"comments":{"nodes":[]}}}}}' >"$tmp/chain.1"
check "sub-issues come before the body's list" "#12" "$(ch 10 | grep -o '^#1[0-9]*' | grep -v '#10' | tr '\n' ' ' | sed 's/ $//')"
ch x >/dev/null 2>&1
check "chain of a non-number exits 64" 64 $?
# A refused read is not an epic with no parts: exit 2 and one line why.
printf '%s\n' '#!/usr/bin/env bash' 'echo "HTTP 401: Bad credentials" >&2' 'echo "second line" >&2' 'exit 1' >"$tmp/bin/gh"
out=$(ch 10 2>"$tmp/chain.err")
check "chain with GitHub refusing exits 2" 2 $?
check "and prints nothing on stdout" "" "$out"
check "and says which factory, which read and why, on one line" \
  "millwright: t1: chain #10: GitHub not read (epic): HTTP 401: Bad credentials" "$(cat "$tmp/chain.err")"
printf '%s\n' '{"data":{"repository":{"issue":{"title":"E","body":"- #11","subIssues":{"nodes":[]},"comments":{"nodes":[]}}}}}' >"$tmp/chain.1"
cat >"$tmp/bin/gh" <<'SH'
#!/usr/bin/env bash
n=$(($(cat "$CHAIN_N" 2>/dev/null || echo 0) + 1)); echo "$n" >"$CHAIN_N"
[ "$n" -eq 1 ] || { echo "HTTP 502" >&2; exit 1; }
cat "$CHAIN_DIR/chain.$n"
SH
ch 10 >/dev/null 2>"$tmp/chain.err"
check "a later read refused exits 2 too, naming it" "2 parts" "$? $(grep -o 'parts' "$tmp/chain.err")"
echo '{"data":{"repository":{"issue":{"title":"E","body":"","subIssues":{"nodes":[]},"comments":{"nodes":[]}}}}}' >"$tmp/chain.1"
out=$(ch 10 2>&1)
check "an epic with no parts read whole exits 0" "0 no parts found" "$? $(tail -1 <<<"$out")"
# The tehas adapter's overlap, against a stub industry-millwright that
# records its arguments and exits with $MWB_RC; its logic has Rust tests.
cat >"$tmp/bin/industry-millwright" <<'SH'
#!/usr/bin/env bash
[ "${1:-}" = mem ] && exec "$MW_REAL" "$@"
echo "$*" >>"$MWB_LOG"
[ "${MWB_RC:-0}" -eq 1 ] && echo "running #10 lib/config.sh"
exit "${MWB_RC:-0}"
SH
chmod +x "$tmp/bin/industry-millwright"
export MWB_LOG=$tmp/mwb.log
ov() { MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" overlap "$@"; }
: >"$MWB_LOG"
ov 12 >/dev/null 2>&1
check "overlap with none exits 0" 0 $?
check "overlap hands the repository and the issue to industry-millwright" "overlap --repo o/r 12" "$(cat "$MWB_LOG")"
out=$(MWB_RC=1 ov 12)
check "an overlap exits 1" 1 $?
check "and prints what it meets" "running #10 lib/config.sh" "$out"
MWB_RC=2 ov 12 >/dev/null 2>&1
check "an unreadable line exits 2" 2 $?
MWB_RC=3 ov 12 >/dev/null 2>&1
check "an issue that names no paths exits 3" 3 $?
: >"$MWB_LOG"
ov x >/dev/null 2>&1
check "overlap of a non-number exits 64" 64 $?
ov >/dev/null 2>&1
check "overlap of no issue exits 64" 64 $?
check "and industry-millwright was not run" 0 "$(wc -l <"$MWB_LOG")"
m1 MW_REACH=mcp MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key"
printf '#!/usr/bin/env bash\nexit 0\n' >"$tmp/bin/industry-mcp"
chmod +x "$tmp/bin/industry-mcp"
mf overlap 12 >/dev/null 2>&1
check "mcp reach: overlap reads GitHub the same way" "0 overlap --repo o/r 12" "$? $(cat "$MWB_LOG")"
# The tehas adapter's takeover only routes: the logic, its ssh and git have
# Rust tests against a fixture workspace.
: >"$MWB_LOG"
err=$(mf takeover 12 2>&1 >/dev/null)
check "mcp reach: takeover exits 69" 69 $?
check "and names the finish ask instead" 1 "$(grep -c 'ask the factory to finish the cycle' <<<"$err")"
check "and industry-millwright was not run" 0 "$(wc -l <"$MWB_LOG")"
to() { MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" takeover "$@"; }
to 12 >/dev/null 2>&1
check "takeover hands the repository and the issue to industry-millwright" "0 takeover --repo o/r 12" "$? $(tail -n 1 "$MWB_LOG")"
to 12 --ci-red-on runner-a >/dev/null 2>&1
check "takeover passes on the runner CI is red on" "takeover --repo o/r 12 --ci-red-on runner-a" "$(tail -n 1 "$MWB_LOG")"
for rc in 1 2 3 4 5 78; do
  MWB_RC=$rc to 12 >/dev/null 2>&1
  check "takeover keeps its exit code $rc" "$rc" $?
done
: >"$MWB_LOG"
to x >/dev/null 2>&1
check "takeover of a non-number exits 64" 64 $?
to >/dev/null 2>&1
check "takeover of no issue exits 64" 64 $?
check "and industry-millwright was not run" 0 "$(wc -l <"$MWB_LOG")"
check "takeover is in the usage" 1 "$(MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" nope 2>&1 | grep -c 'takeover <issue>')"
check "the usage ends where the header does" 1 "$(MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" nope 2>&1 | tail -n 1 | grep -c 'which exits 0')"
grep -v '^MW_SSH_HOST=' "$tmp/other/t1.env" >"$tmp/other/t2.env"
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t2.env "$here/factory" takeover 12 >/dev/null 2>&1
check "takeover without MW_SSH_HOST exits 78" 78 $?
# The tehas adapter's stuck and titles, against the same stub: the logic has
# Rust tests. titles hands over what tehas api printed, and an empty input
# when it could not be read.
printf 'MW_FACTORY_LOGIN=f-bot[bot]\n' >>"$tmp/other/t1.env"
cat >"$tmp/bin/industry-millwright" <<'SH'
#!/usr/bin/env bash
[ "${1:-}" = mem ] && exec "$MW_REAL" "$@"
echo "$* stdin=$(timeout 1 cat)" >>"$MWB_LOG"
exit "${MWB_RC:-0}"
SH
: >"$MWB_LOG"
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" stuck </dev/null >/dev/null
check "stuck hands the repository and the login over" "stuck --repo o/r --login f-bot[bot] stdin=" "$(cat "$MWB_LOG")"
: >"$MWB_LOG"
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" stale </dev/null >/dev/null
check "stale takes 12 hours unset and ignores no one" "stale --repo o/r --login f-bot[bot] --hours 12 stdin=" "$(cat "$MWB_LOG")"
: >"$MWB_LOG"
MW_STALE_HOURS=6 MW_MILLWRIGHT_LOGIN='mw[bot]' MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" stale </dev/null >/dev/null
check "stale passes the hours and the millwright's login" "stale --repo o/r --login f-bot[bot] --hours 6 --ignore mw[bot] stdin=" "$(cat "$MWB_LOG")"
MWB_RC=2 MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" stale </dev/null >/dev/null 2>&1
check "stale keeps its exit code" 2 $?
# The merge read is the same delegate: GitHub only, so it works over either
# reach, and its logic has Rust tests (crates/millwright/tests/merge.rs).
: >"$MWB_LOG"
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" merges </dev/null >/dev/null
check "merges hands the repository, the login and 48 hours over" "merges --repo o/r --login f-bot[bot] --hours 48 stdin=" "$(cat "$MWB_LOG")"
: >"$MWB_LOG"
MW_MERGE_HOURS=6 MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" merges </dev/null >/dev/null
check "merges takes the hours it is told" "merges --repo o/r --login f-bot[bot] --hours 6 stdin=" "$(cat "$MWB_LOG")"
MWB_RC=2 MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" merges </dev/null >/dev/null 2>&1
check "merges keeps its exit code" 2 $?
grep -v '^MW_FACTORY_LOGIN=' "$tmp/other/t3.env" >"$tmp/other/t4.env"
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t4.env "$here/factory" merges >/dev/null 2>&1
check "merges without MW_FACTORY_LOGIN exits 78" 78 $?
cat >"$tmp/bin/ssh" <<'SH'
#!/usr/bin/env bash
echo "$*" >>"$GATE_LOG"
[ "${API_RC:-0}" -eq 0 ] && echo '{"api":1}'
exit "${API_RC:-0}"
SH
: >"$MWB_LOG"
: >"$GATE_LOG"
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" titles >/dev/null
check "titles reads tehas api on the host" 1 "$(grep -c 'tehas/bin/tehas api --json' "$GATE_LOG")"
check "titles hands over what it read" 'titles --repo o/r --login f-bot[bot] --api-stdin stdin={"api":1}' "$(cat "$MWB_LOG")"
: >"$MWB_LOG"
API_RC=1 MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" titles >/dev/null 2>&1
check "tehas api unread: an empty input" 'titles --repo o/r --login f-bot[bot] --api-stdin stdin=' "$(cat "$MWB_LOG")"
MWB_RC=3 MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" titles >/dev/null 2>&1
check "titles keeps its exit code" 3 $?
MWB_RC=2 MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" stuck >/dev/null 2>&1 </dev/null
check "stuck keeps the not-read exit, never 0" 2 $?
grep -v '^MW_FACTORY_LOGIN=' "$tmp/other/t1.env" >"$tmp/other/t3.env"
MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t3.env "$here/factory" stuck >/dev/null 2>&1
check "stuck without MW_FACTORY_LOGIN exits 78" 78 $?
check "stuck, titles, stale and merges are in the usage" 4 "$(MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" nope 2>&1 | grep -cE '^#   (stuck|titles|stale|merges) ')"
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key" MW_GATE=gate MW_FACTORY_LOGIN='f-bot[bot]'
: >"$GATE_LOG"
: >"$MWB_LOG"
mf titles >/dev/null
check "mcp reach: titles asks the gate, whole" "gate factory api m1" "$(cat "$GATE_LOG")"
check "mcp reach: and hands over what it read" 'titles --repo o/r --login f-bot[bot] --api-stdin stdin={"api":1}' "$(cat "$MWB_LOG")"
m1 MW_REACH=mcp MW_GRANT=millwright MW_MCP_URL=http://f MW_MCP_KEY_FILE="$tmp/mcp.key" MW_FACTORY_LOGIN='f-bot[bot]'
: >"$MWB_LOG"
mf titles >/dev/null
check "mcp reach without a gate: an empty input" 'titles --repo o/r --login f-bot[bot] --api-stdin stdin=' "$(cat "$MWB_LOG")"
rm "$tmp/bin/industry-millwright" "$tmp/bin/industry-mcp"
err=$(PATH="$tmp/bin:/usr/bin:/bin" ov 12 2>&1 >/dev/null)
check "overlap without industry-millwright exits 78" 78 $?
check "and says so" 1 "$(grep -c 'needs industry-millwright on PATH' <<<"$err")"
err=$(PATH="$tmp/bin:/usr/bin:/bin" to 12 2>&1 >/dev/null)
check "takeover without industry-millwright exits 78" 78 $?
check "and says so" 1 "$(grep -c 'takeover needs industry-millwright on PATH' <<<"$err")"
PATH="$tmp/bin:/usr/bin:/bin" MW_FACTORY='' MW_FACTORY_FILE=$tmp/other/t1.env "$here/factory" titles >/dev/null 2>&1
check "titles without industry-millwright exits 78" 78 $?
# release, against a gh that keeps the tracker's body in a file and answers
# each part's state from $REL/<n>.json.
export REL=$tmp/rel; mkdir -p "$REL"
cat >"$tmp/bin/gh" <<'SH'
#!/usr/bin/env bash
case "$1 $2" in
  "issue view")
    case "$*" in
      *"-q .body"*) cat "$REL/body.$3" ;;
      *"-q .title"*) cat "$REL/title.$3" ;;
    esac ;;
  "issue edit") n=$3; shift 3
    while [ $# -gt 0 ]; do
      case $1 in --body-file) cp "$2" "$REL/body.$n" ;; --title) printf '%s\n' "$2" >"$REL/title.$n" ;; esac
      shift
    done ;;
  "api graphql") n=$(printf '%s\n' "$@" | sed -n 's/^n=//p'); cat "$REL/$n.json" 2>/dev/null || echo '{"data":{"repository":{"issueOrPullRequest":{"__typename":"Issue","state":"OPEN","title":"t","labels":{"nodes":[]},"closedByPullRequestsReferences":{"nodes":[]},"subIssues":{"nodes":[]}}}}}' ;;
  "release list") echo v1.2.0 ;;
  "release view") echo 2026-01-01T00:00:00Z ;;
  "pr list") printf '%s\n' "31 21 fix a" "32 - chore b" "33 40 part of the epic" ;;
esac
SH
issue() { # n state labels [subs]
  echo "{\"data\":{\"repository\":{\"issueOrPullRequest\":{\"__typename\":\"Issue\",\"state\":\"$2\",\"title\":\"t$1\",\"labels\":{\"nodes\":[$3]},\"closedByPullRequestsReferences\":{\"nodes\":[]},\"subIssues\":{\"nodes\":[${4:-}]}}}}}" >"$REL/$1.json"
}
rel() { MW_FACTORY=f1 "$here/release" "$@"; }
echo "v1.2.1 fixes" >"$REL/title.100"
printf '%s\n' '## Parts' '' '1. [ ] the first: #21. #22 depends on it.' '2. [x] the second: #23' '' '## Done when' '' '- tagged' >"$REL/body.100"
issue 21 CLOSED ''
issue 23 OPEN '{"name":"tehas:running"}'
issue 25 OPEN '{"name":"tehas:ready"}'
issue 40 OPEN '' '{"number":41,"state":"OPEN"}'
echo "t25" >"$REL/title.25"; echo "t40" >"$REL/title.40"
out=$(rel show 100)
check "show: a part's state, the first number of its line only" "part      21 done t21|part      23 running t23" \
  "$(grep '^part' <<<"$out" | tr '\n' '|' | sed 's/|$//')"
check "show: a merged pull request no part covers is untracked" "untracked #32 (closes -) chore b|untracked #33 (closes 40) part of the epic" \
  "$(grep '^untracked' <<<"$out" | tr '\n' '|' | sed 's/|$//')"
rel show 100 >/dev/null
check "show exits 1 while a part is open" 1 $?
rel take 100 40 "an epic" >/dev/null 2>&1
check "take refuses an epic without --epic" 64 $?
rel take 100 40 "an epic" --epic >/dev/null 2>&1
check "and a patch takes no epic at all" 64 $?
rel take 100 25 "an urgent fix" >/dev/null
check "take adds the part after the last one" "1. [ ] the first: #21. #22 depends on it.|2. [x] the second: #23|- [ ] #25 t25||" \
  "$(sed -n '3,6p' "$REL/body.100" | tr '\n' '|')"
rel drop 100 23 "needs a schema change" >/dev/null
check "drop moves the part to Moved out with its reason" "## Moved out||- #23: needs a schema change ($(date -u +%Y-%m-%d))" \
  "$(sed -n '/^## Moved out/,$p' "$REL/body.100" | tr '\n' '|' | sed 's/|$//')"
check "and it is no longer a part" 0 "$(grep -c '\[.\] the second' "$REL/body.100")"
echo "t23" >"$REL/title.23"
rel take 100 23 "the schema change was dropped" >/dev/null
check "take brings a moved-out part back" "0 1" \
  "$(sed -n '/^## Moved out/,$p' "$REL/body.100" | grep -c '#23') $(grep -c '^- \[ \] #23' "$REL/body.100")"
rel tick 100 >/dev/null
check "tick checks the parts that are done" 1 "$(grep -c '^1\. \[x\] the first' "$REL/body.100")"
echo "v2.0.0 the big one" >"$REL/title.101"; : >"$REL/body.101"
rel take 101 25 "x" >/dev/null 2>&1
check "a major release is the owner's: take refuses" 64 $?
echo "v1.3.0 minor" >"$REL/title.102"; printf '## Parts\n' >"$REL/body.102"
rel take 102 40 "the epic" --epic >/dev/null
check "a minor takes an epic with --epic" 1 "$(grep -c '^- \[ \] #40' "$REL/body.102")"
echo "v1.2.4 fixes" >"$REL/title.103"
printf '%s\n' '## Parts' '' '1. [ ] done one #21' '2. [ ] open one #25' '' '## Done when' '' '- tagged' >"$REL/body.103"
rel shipped 103 v1.2.4 v1.2.5 >/dev/null
check "shipped moves the done parts under their own heading" "## Shipped in v1.2.4||- [x] done one #21||" \
  "$(sed -n '/^## Shipped/,/^## Done/p' "$REL/body.103" | sed '$d' | tr '\n' '|')"
check "and renames the tracker to the next version" "v1.2.5 fixes" "$(cat "$REL/title.103")"
check "and leaves the open ones in Parts" 1 "$(sed -n '/^## Parts/,/^## Shipped/p' "$REL/body.103" | grep -c '#25')"
rel shipped 103 v1.2 v1.2.5 >/dev/null 2>&1
check "shipped refuses a tag that is no version" 64 $?
# Pseudonyms: stable, private, numbered on a clash.
ps() { "$here/pseudonym" "$@"; }
p1=$(ps "Project for Corporation A")
check "a pseudonym is an adjective and an animal" 1 "$(grep -cE '^[a-z]+-[a-z]+$' <<<"$p1")"
check "the same name gets the same pseudonym" "$p1" "$(ps "project  for corporation a")"
check "the table holds the name, lower case" 1 "$(ps list | grep -c "^project for corporation a	$p1$")"
check "the salt and table are private" "600 600" "$(stat -c %a "$HOME/.config/millwright/pseudonym.salt" "$HOME/.local/share/millwright/pseudonyms.tsv" | tr '\n' ' ' | sed 's/ $//')"
ps >/dev/null 2>&1
check "no name exits 64" 64 $?
mv "$HOME/.config/millwright/pseudonym.salt" "$tmp/salt.kept"
p2=$(MW_PSEUDONYMS=$tmp/other.tsv ps "Project for Corporation A")
mv "$tmp/salt.kept" "$HOME/.config/millwright/pseudonym.salt"
check "another salt gives another pick (or the same by chance, never the name)" 0 "$(grep -ci corporation <<<"$p2")"
pick=$(MW_PSEUDONYMS=$tmp/probe.tsv ps "Clash Source")
printf 'taken name\t%s\n' "$pick" >>"$HOME/.local/share/millwright/pseudonyms.tsv"
check "a pick another name holds is numbered" "$pick-2" "$(ps "Clash Source")"

# The queue takes no argument (the read) or one move as JSON; anything else
# is a wrong call, stopped before settings or industry-workshop are looked at,
# with both forms named.
q() { MW_FACTORY=f1 "$here/queue" "$@"; }
err=$(q next 2>&1 >/dev/null)
check "queue next is not a move: 64" 64 $?
check "and the usage names the read form" 1 "$(grep -c '^usage: queue  ' <<<"$err")"
check "and the move's shape" 1 "$(grep -c '{"kind":"loose","issue":9,"at":0}' <<<"$err")"
check "and says the argument was taken as a move" 1 "$(grep -c "takes a move as JSON, not 'next'" <<<"$err")"
q '{}' '{}' >/dev/null 2>&1
check "two arguments: 64" 64 $?
check "queue --help prints the usage and exits 0" "1" "$("$here/queue" --help | grep -c '^usage: queue  ')"

exit "$fails"
