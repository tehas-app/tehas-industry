#!/usr/bin/env bash
# Tests for the fixer: its grant and the cycle history it reads
# (lib/fixer.sh), and a run of libexec/fix against a stub docker and a stub
# gh.
# shellcheck disable=SC2016  # stub bodies and snippets are expanded when they run
# shellcheck source=test/lib.sh
. "$(dirname "$0")/lib.sh"

home=$T/home/tehas
cycles=$home/state/cycles
SUM=$(printf 'a%.0s' {1..64})
OTHER=$(printf 'b%.0s' {1..64})

# lib <snippet>: run it with the settings and the fixer's library loaded.
lib() { t_run '. "$T_ROOT/lib/config.sh"; . "$T_ROOT/lib/labels.sh"; . "$T_ROOT/lib/fixer.sh"; tehas_load || exit 78; '"$1"; }
# record <issue> <JSON>: the approval record of the issue's last start.
record() { mkdir -p "$cycles"; printf '%s\n' "$2" >"$cycles/$1.approved.json"; }
person() { echo "{\"at\":\"2026-10-01T00:00:00Z\",\"by\":\"${1:-alice}\",\"how\":\"label\",\"body_sha256\":\"$SUM\",\"links\":[]}"; }
by_fixer() { # <starts> [<rests_on>]
  echo "{\"at\":\"2026-10-02T00:00:00Z\",\"by\":\"tehas-fixer\",\"how\":\"fixer\",\"body_sha256\":\"$SUM\",\"links\":[],\"fixer_starts\":$1,\"rests_on\":${2:-$(person)}}"
}
grant() { lib "if tehas_fixer_grant ${1:-7} ${2:-$SUM}; then echo \"yes \$tehas_fixer_count \$(jq -r .by <<<\"\$tehas_fixer_rests_on\")\"; else echo \"no: \$tehas_fixer_why\"; fi"; }

t_instance "${T_MINIMAL[@]}" TEHAS_FIXER_LOGIN=tehas-fixer

# --- The grant ---------------------------------------------------------------
t_case "the fixer is the account the instance names, and nobody when it names none"
lib 'tehas_fixer_is tehas-fixer && echo a; tehas_fixer_is alice || echo b; tehas_fixer_is "" || echo c'
t_eq "$t_out" "a
b
c"
t_instance "${T_MINIMAL[@]}"
lib 'tehas_fixer_on || echo off; tehas_fixer_is "" || echo nobody'
t_eq "$t_out" "off
nobody"
t_instance "${T_MINIMAL[@]}" TEHAS_FIXER_LOGIN=tehas-fixer

t_case "with no approval record the fixer may not start an issue"
rm -rf "$cycles"
grant
t_eq "$t_out" "no: no person approved an earlier cycle of it, so the fixer may not start one"

t_case "a person's approval, body unchanged: the first fixer start"
record 7 "$(person)"
grant
t_eq "$t_out" "yes 1 alice"

t_case "a fixer start rests on the person's approval it carries, and counts on"
record 7 "$(by_fixer 1)"
grant
t_eq "$t_out" "yes 2 alice"

t_case "at the limit the fixer may start no more"
record 7 "$(by_fixer 2)"
grant
t_contains "$t_out" "no: the fixer has started 2 cycles on it since alice approved it, the limit"
t_instance "${T_MINIMAL[@]}" TEHAS_FIXER_LOGIN=tehas-fixer TEHAS_FIXER_MAX_RETRIES=3
grant
t_eq "$t_out" "yes 3 alice"
t_instance "${T_MINIMAL[@]}" TEHAS_FIXER_LOGIN=tehas-fixer

t_case "a body that is not the one the person approved starts nothing"
record 7 "$(person)"
grant 7 "$OTHER"
t_eq "$t_out" "no: its text is not the text alice approved"

t_case "the control issue is never the fixer's"
record 1 "$(person)"
grant 1
t_eq "$t_out" "no: it is the control issue"

t_case "an approval by an account no longer allowed, or one of the shape tehas does not know, grants nothing"
for bad in "$(person mallory)" "$(by_fixer 1 null)" "$(by_fixer 1 "$(by_fixer 1)")" "$(by_fixer 0)" "$(by_fixer '"1"')" \
  '{"by":"alice","how":"label"}' 'not json' "$(person | jq -c '.how = "fixer"')"; do
  record 7 "$bad"
  grant
  t_contains "$t_out" "no: "
done

t_case "a record that is a link grants nothing"
person >"$T/elsewhere.json"
rm -f "$cycles/7.approved.json"
ln -s "$T/elsewhere.json" "$cycles/7.approved.json"
grant
t_contains "$t_out" "no: no person approved"
rm -f "$cycles/7.approved.json"

# --- History -----------------------------------------------------------------
t_case "the history keeps one line per call, the last 50, and skips what is not an object"
rm -rf "$cycles"
mkdir -p "$cycles"
lib 'for i in $(seq 1 55); do tehas_cycle_history_add 7 "{\"n\":$i}"; done; tehas_cycle_history_add 7 "[1]" || echo refused; echo garbage >>"$TEHAS_HOME/state/cycles/7.history.jsonl"; tehas_cycle_history 7 | jq -s -c "[length, .[0].n, .[-1].n]"'
t_eq "$t_out" "refused
[50,6,55]"

t_case "two parks are the same park when step, cap, park reason and failure agree"
lib 'jq -n -c "$(tehas_park_signature)"'\''[{step: "review", cap: "x", park_reason: null}, {step: "review", cap: "x", reason: "other words"}, {step: "plan", cap: "x"}] | map(park_signature) | [.[0] == .[1], .[0] == .[2]]'\'
t_eq "$t_out" "[true,false]"

# --- A run -------------------------------------------------------------------
fix="$T_ROOT/libexec/fix"
fx=$T/fx
# gh answers from fixture files, and says which token each call carried.
t_stub gh '
printf "%s %s %s\n" "${GH_TOKEN:-bot}" "$1" "$2" >>"$T/calls/gh-token"
case "$1 $2" in
  "api user") if [ "${GH_TOKEN:-}" = fixer-token ]; then cat "$T/fx/fixer-user.json"; else cat "$T/fx/bot-user.json"; fi ;;
  "issue list") cat "$T/fx/parked.json" || exit 1 ;;
  # The issue now: as listed, unless a case changed it since.
  "issue view") jq --argjson n "$3" ".[] | select(.number == \$n) | . + {state: \"OPEN\"}" "$T/fx/now.json" 2>/dev/null ||
    jq --argjson n "$3" ".[] | select(.number == \$n) | . + {state: \"OPEN\"}" "$T/fx/parked.json" ;;
  "api graphql") cat "$T/fx/past.json" || exit 1 ;;
  "api repos/acme/widget/issues/"*)
    n=${2#repos/acme/widget/issues/}
    cat "$T/fx/comments-${n%%/*}.json" 2>/dev/null || echo "[]" ;;
  "issue comment")
    [ ! -e "$T/fx/comment-fails" ] || exit 1
    n=$3
    while [ "$#" -gt 0 ]; do [ "$1" = --body-file ] && cp "$2" "$T/calls/comment-$n.md"; shift; done ;;
  "issue edit") [ ! -e "$T/fx/edit-fails" ] || exit 1 ;;
esac'
# docker run leaves the decisions fixture in the out mount and keeps a copy of
# what it was given.
t_stub docker 'case "$1" in
  info) cat "$T/docker.info" ;;
  run)
    printf "%s\n" "$@" >"$T/calls/docker-run"
    while [ "$#" -gt 0 ]; do
      case "$2" in
        *:/fix/out) out=${2%%:/fix/out} ;;
        *:/fix/in:ro) rm -rf "$T/calls/in"; cp -R "${2%%:/fix/in:ro}" "$T/calls/in" ;;
      esac
      shift
    done
    [ ! -e "$T/fx/decisions.json" ] || cp "$T/fx/decisions.json" "$out/decisions.json"
    exit "$(cat "$T/fx/docker-rc" 2>/dev/null || echo 0)" ;;
esac'
t_stub systemctl 'cat "$T/slice.show"'
slice_good() {
  printf '%s\n' FragmentPath=/etc/systemd/system/tehas.slice ActiveState=active MemoryMax=8589934592 >"$T/slice.show"
  echo "systemd 2" >"$T/docker.info"
  slice_state 0.00
}
WSUM=$(printf 'Words.' | sha256sum | cut -d' ' -f1)
# park <issue> <step> <cap> [<provider>]: one parked end in the issue's history.
park() {
  jq -n -c --arg at "2026-10-0$((RANDOM % 9 + 1))T00:00:00Z" --arg step "$2" --arg cap "$3" --argjson provider "${4:-false}" \
    '{$at, status: "handoff", $step, $cap, $provider, parked: true}' >>"$cycles/$1.history.jsonl"
}
# parked_issue <issue> [<record>]: open, parked, approved by alice on "Words.".
parked_issue() {
  local list
  list=$(cat "$fx/parked.json" 2>/dev/null || echo '[]')
  jq -c --argjson n "$1" '. + [{number: $n, title: "Issue \($n)", body: "Words.",
    labels: [{name: "needs-human-attention"}, {name: "tehas:question"}]}]' <<<"$list" >"$fx/parked.json"
  printf '%s\n' "${2:-{\"at\":\"2026-10-01T00:00:00Z\",\"by\":\"alice\",\"how\":\"label\",\"body_sha256\":\"$WSUM\",\"links\":[]\}}" >"$cycles/$1.approved.json"
}
decide() { printf '%s\n' "$1" >"$fx/decisions.json"; }
run_reset() {
  rm -rf "$fx" "$home" "$T"/calls/*
  mkdir -p "$fx" "$cycles" "$home/logs" "$T/home/.pi/agent"
  echo '{"providers":{"test-provider":{"baseUrl":"http://models.test/v1","apiKey":"unused"}}}' >"$T/home/.pi/agent/models.json"
  echo '{"login":"tehas-fixer"}' >"$fx/fixer-user.json"
  echo '{"login":"tehas-bot"}' >"$fx/bot-user.json"
  echo '[]' >"$fx/parked.json"
  echo '{"data":{"search":{"nodes":[{"number":40,"title":"An old park","closedAt":"2026-09-01T00:00:00Z","labels":{"nodes":[{"name":"tehas:shipped"}]},
    "comments":{"nodes":[{"databaseId":555,"author":{"login":"alice"},"createdAt":"2026-08-30T00:00:00Z","body":"Retry fixed it."}]}}]}}}' >"$fx/past.json"
  slice_good
  T_ENV=("TEHAS_CGROUP_ROOT=$T_CGROUP" TEHAS_FIXER_TOKEN=fixer-token)
  t_instance "${T_MINIMAL[@]}" TEHAS_FIXER_LOGIN=tehas-fixer TEHAS_WORK_IMAGES=1
}
logline() { grep ' fix: ' <<<"$t_out" | tail -n 1; }

t_case "with no fixer account the run is off and asks nobody"
run_reset
t_instance "${T_MINIMAL[@]}"
t_run "$fix"
t_eq "$t_rc" 0
t_contains "$t_out" "the fixer is off"
t_eq "$(t_calls gh)$(t_calls docker)" ""

t_case "an argument is refused: exit 64"
t_run "$fix now"
t_eq "$t_rc" 64

t_case "without its token the fixer stops before GitHub: exit 78"
run_reset
T_ENV=("TEHAS_CGROUP_ROOT=$T_CGROUP")
t_run "$fix"
t_eq "$t_rc" 78
t_contains "$t_out" "TEHAS_FIXER_TOKEN is not set"
t_eq "$(t_calls gh)" ""

t_case "a token of another account stops the run: exit 78"
run_reset
echo '{"login":"someone"}' >"$fx/fixer-user.json"
t_run "$fix"
t_eq "$t_rc" 78
t_contains "$t_out" "TEHAS_FIXER_TOKEN is the token of 'someone', not of TEHAS_FIXER_LOGIN (tehas-fixer)"
t_lacks "$(t_calls gh)" "issue list"

t_case "a bot that is the fixer stops the run: exit 78"
run_reset
echo '{"login":"tehas-fixer"}' >"$fx/bot-user.json"
t_run "$fix"
t_eq "$t_rc" 78

t_case "nothing parked: no model, one line"
run_reset
t_run "$fix"
t_eq "$t_rc" 0
t_contains "$(logline)" "waiting=0"
t_eq "$(t_calls docker)" ""

t_case "an issue no person approved, or whose text changed since, is not the fixer's: no model"
run_reset
parked_issue 7
rm -f "$cycles/7.approved.json"
parked_issue 8 "{\"at\":\"2026-10-01T00:00:00Z\",\"by\":\"alice\",\"how\":\"label\",\"body_sha256\":\"$(printf 'c%.0s' {1..64})\",\"links\":[]}"
t_run "$fix"
t_eq "$t_rc" 0
t_contains "$(logline)" "waiting=0 not-the-fixers=2"
t_eq "$(t_calls docker)" ""

t_case "the control issue, a running issue, a queued one and one left to a person are not read"
run_reset
for n in 1 9 10 11; do parked_issue "$n"; done
jq -c 'map(if .number == 9 then .labels += [{name: "tehas:running"}] elif .number == 10 then .labels += [{name: "tehas:ready"}]
  elif .number == 11 then .labels += [{name: "tehas:fixer-escalated"}] else . end)' "$fx/parked.json" >"$fx/p" && mv "$fx/p" "$fx/parked.json"
t_run "$fix"
t_contains "$(logline)" "waiting=0"
t_eq "$(t_calls docker)" ""

t_case "the model is given each waiting issue, its comments, its history and what it may decide, and past tickets"
run_reset
parked_issue 7
park 7 review step-failed:review
echo '[{"id":91,"user":{"login":"tehas-bot"},"created_at":"2026-10-03T00:00:00Z","body":"Tehas cycle stopped."}]' >"$fx/comments-7.json"
decide '{"decisions":[]}'
t_run "$fix"
t_eq "$t_rc" 0
t_eq "$(cd "$T/calls/in" && find . -type f | LC_ALL=C sort | tr '\n' ' ')" \
  "./decisions.json ./issues/7/allowed.json ./issues/7/comments.json ./issues/7/history.jsonl ./issues/7/issue.json ./precedent.json "
t_eq "$(jq -c . "$T/calls/in/issues/7/allowed.json")" '{"actions":["retry","change","person"],"starts":0,"max":2,"outage":false}'
t_eq "$(jq -c '.[0] | [.id, .by, .text]' "$T/calls/in/issues/7/comments.json")" '[91,"tehas-bot","Tehas cycle stopped."]'
t_eq "$(jq -c '.[0] | [.number, .comments[0].id]' "$T/calls/in/precedent.json")" '[40,555]'
t_contains "$(logline)" "waiting=1 read=1 given=0"

t_case "the container is given the inputs read-only, one directory to write, the models and no token"
args=$(t_calls docker-run)
t_contains "$args" "$home/tmp/fix/run-"
t_eq "$(grep -c ':/fix/in:ro$' <<<"$args")" 1
t_eq "$(grep -c ':/fix/out$' <<<"$args")" 1
t_eq "$(grep -c ':/home/vscode/.pi/agent/models.json:ro$' <<<"$args")" 1
t_eq "$(grep -A1 -x -e '-v' <<<"$args" | grep -cvx -e '-v' -e '--')" 3
t_eq "$(grep -A1 -x -e '-e' <<<"$args" | grep -vx -e '-e' -e '--' | tr '\n' ' ')" "HOME=/home/vscode "
t_lacks "$args" "fixer-token"
t_contains "$args" "--cgroup-parent"
t_contains "$args" "read,grep,find,ls,write"

t_case "a retry with precedent: the fixer comments with its marker, then applies tehas:ready, with its own token"
run_reset
parked_issue 7
park 7 review step-failed:review
decide '{"decisions":[{"issue":7,"action":"retry","why":"The gate failed on a network error. @alice <!-- x -->","precedent":[{"issue":40}]}]}'
t_run "$fix"
t_eq "$t_rc" 0
t_contains "$(t_calls gh)" "issue edit 7 --repo acme/widget --add-label tehas:ready"
c=$(cat "$T/calls/comment-7.md")
t_eq "$(head -n 1 <<<"$c")" "<!-- tehas:fixer issue=7 action=retry -->"
t_contains "$c" "**Decision:** start this issue again as it is."
t_contains "$c" $'@​alice &lt;!-- x -->'
t_contains "$c" "**Precedent:** #40"
t_eq "$(grep -n . "$T/calls/gh" | grep -E 'issue (comment|edit)' | cut -d: -f2- | cut -d' ' -f1-2 | tr '\n' ' ')" "issue comment issue edit "
t_eq "$(grep -E ' issue (comment|edit)$' "$T/calls/gh-token" | cut -d' ' -f1 | sort -u)" "fixer-token"
t_eq "$(grep -E ' issue list$' "$T/calls/gh-token" | cut -d' ' -f1)" "bot"
t_contains "$(logline)" "retry=1 change=0 person=0 issues=#7"
t_eq "$(jq -c '.decisions | map([.action, .park_at != ""])' "$home/state/fix/7.json")" '[["retry",true]]'

t_case "once it decided to start an issue again, the next run leaves it to the dispatcher"
rm -rf "$T"/calls/*
t_run "$fix"
t_contains "$(logline)" "waiting=0"
t_eq "$(t_calls docker)" ""

t_case "a retry that names no past ticket the factory can find is left to a person"
run_reset
parked_issue 7
park 7 review step-failed:review
decide '{"decisions":[{"issue":7,"action":"retry","why":"Looks transient.","precedent":[{"issue":999},{"issue":40,"comment":1}]}]}'
t_run "$fix"
t_contains "$(t_calls gh)" "issue edit 7 --repo acme/widget --add-label tehas:fixer-escalated"
t_lacks "$(t_calls gh)" "tehas:ready"
t_contains "$(cat "$T/calls/comment-7.md")" "The fixer would have chosen retry, but it named no past ticket the factory could find. Its reason: Looks transient."
t_eq "$(head -n 1 "$T/calls/comment-7.md")" "<!-- tehas:fixer issue=7 action=person -->"
t_contains "$(logline)" "demoted=1"

t_case "a retry after a provider outage needs no precedent"
run_reset
parked_issue 7
park 7 develop step-failed:develop true
decide '{"decisions":[{"issue":7,"action":"retry","why":"The provider was down and answers now."}]}'
t_run "$fix"
t_contains "$(t_calls gh)" "--add-label tehas:ready"
t_eq "$(jq -c .outage "$T/calls/in/issues/7/allowed.json")" true

t_case "a change with a precedent comment goes in quoted, and starts again"
run_reset
parked_issue 7 "{\"at\":\"2026-10-02T00:00:00Z\",\"by\":\"tehas-fixer\",\"how\":\"fixer\",\"body_sha256\":\"$WSUM\",\"links\":[],\"fixer_starts\":1,\"rests_on\":{\"at\":\"2026-10-01T00:00:00Z\",\"by\":\"alice\",\"how\":\"label\",\"body_sha256\":\"$WSUM\"}}"
park 7 review step-failed:review
decide '{"decisions":[{"issue":7,"action":"change","why":"Review failed on the same file.","change":"Read docs first.\nThen plan.","precedent":[{"issue":40,"comment":555}]}]}'
t_run "$fix"
t_eq "$(jq -c .actions "$T/calls/in/issues/7/allowed.json")" '["change","person"]'
t_contains "$(t_calls gh)" "--add-label tehas:ready"
t_contains "$(cat "$T/calls/comment-7.md")" "> Read docs first.
> Then plan."
t_contains "$(cat "$T/calls/comment-7.md")" "https://github.com/acme/widget/issues/40#issuecomment-555"

t_case "after a fixer start, a plain retry is left to a person"
run_reset
parked_issue 7 "$(jq -c . "$cycles/7.approved.json" 2>/dev/null || echo '{}')"
parked_issue 8 "{\"at\":\"2026-10-02T00:00:00Z\",\"by\":\"tehas-fixer\",\"how\":\"fixer\",\"body_sha256\":\"$WSUM\",\"links\":[],\"fixer_starts\":1,\"rests_on\":{\"at\":\"2026-10-01T00:00:00Z\",\"by\":\"alice\",\"how\":\"label\",\"body_sha256\":\"$WSUM\"}}"
park 8 review step-failed:review
decide '{"decisions":[{"issue":8,"action":"retry","why":"Again.","precedent":[{"issue":40}]}]}'
t_run "$fix"
t_contains "$(cat "$T/calls/comment-8.md")" "it already started a cycle on this issue, so a second must change something"
t_contains "$(t_calls gh)" "issue edit 8 --repo acme/widget --add-label tehas:fixer-escalated"

t_case "a change that repeats the last one is left to a person"
run_reset
parked_issue 7 "{\"at\":\"2026-10-02T00:00:00Z\",\"by\":\"tehas-fixer\",\"how\":\"fixer\",\"body_sha256\":\"$WSUM\",\"links\":[],\"fixer_starts\":1,\"rests_on\":{\"at\":\"2026-10-01T00:00:00Z\",\"by\":\"alice\",\"how\":\"label\",\"body_sha256\":\"$WSUM\"}}"
mkdir -p "$home/state/fix"
echo '{"decisions":[{"at":"2026-09-01T00:00:00Z","action":"change","change":"Read the docs first!"}]}' >"$home/state/fix/7.json"
park 7 review step-failed:review
decide '{"decisions":[{"issue":7,"action":"change","why":"x","change":"read the DOCS first","precedent":[{"issue":40}]}]}'
t_run "$fix"
t_contains "$(cat "$T/calls/comment-7.md")" "its change repeats the last one, which did not work"

t_case "at the limit of starts, only a person"
run_reset
parked_issue 7 "{\"at\":\"2026-10-02T00:00:00Z\",\"by\":\"tehas-fixer\",\"how\":\"fixer\",\"body_sha256\":\"$WSUM\",\"links\":[],\"fixer_starts\":2,\"rests_on\":{\"at\":\"2026-10-01T00:00:00Z\",\"by\":\"alice\",\"how\":\"label\",\"body_sha256\":\"$WSUM\"}}"
park 7 review step-failed:review
decide '{"decisions":[{"issue":7,"action":"change","why":"x","change":"something new","precedent":[{"issue":40}]}]}'
t_run "$fix"
t_eq "$(jq -c .actions "$T/calls/in/issues/7/allowed.json")" '["person"]'
t_contains "$(cat "$T/calls/comment-7.md")" "the fixer has started 2 cycles on it, the limit"

t_case "two parks in a row of the same kind: only a person, however the model words it"
run_reset
parked_issue 7
park 7 review step-failed:review
park 7 review step-failed:review
decide '{"decisions":[{"issue":7,"action":"retry","why":"x","precedent":[{"issue":40}]}]}'
t_run "$fix"
t_eq "$(jq -c .actions "$T/calls/in/issues/7/allowed.json")" '["person"]'
t_contains "$(cat "$T/calls/comment-7.md")" "its last two cycles parked the same way"

t_case "two outages in a row are not the same park"
run_reset
parked_issue 7
park 7 develop step-failed:develop true
park 7 develop step-failed:develop true
decide '{"decisions":[]}'
t_run "$fix"
t_eq "$(jq -c .actions "$T/calls/in/issues/7/allowed.json")" '["retry","change","person"]'

t_case "where a cycle is given no images or files, a change would reach nobody: only retry or a person"
run_reset
t_instance "${T_MINIMAL[@]}" TEHAS_FIXER_LOGIN=tehas-fixer
parked_issue 7
park 7 review step-failed:review
decide '{"decisions":[{"issue":7,"action":"change","why":"x","change":"y","precedent":[{"issue":40}]}]}'
t_run "$fix"
t_eq "$(jq -c .actions "$T/calls/in/issues/7/allowed.json")" '["retry","person"]'
t_contains "$(cat "$T/calls/comment-7.md")" "this instance gives a cycle no images or files"

t_case "at most five decisions a run; one for an issue not waiting, or a second for one issue, is dropped"
run_reset
for n in 11 12 13 14 15 16; do parked_issue "$n"; park "$n" review step-failed:review; done
decide '{"decisions":[{"issue":99,"action":"person","why":"x"},{"issue":11,"action":"person","why":"a"},{"issue":11,"action":"retry","why":"b","precedent":[{"issue":40}]},
  {"issue":12,"action":"person","why":"x"},{"issue":13,"action":"person","why":"x"},{"issue":14,"action":"person","why":"x"},
  {"issue":15,"action":"person","why":"x"},{"issue":16,"action":"person","why":"x"},{"issue":17,"action":"bogus","why":"x"}]}'
t_run "$fix"
t_eq "$(t_calls gh | grep -c '^issue comment')" 5
t_contains "$(logline)" "given=9 invalid=2 demoted=0 over=1"
t_contains "$(logline)" "person=5"

t_case "an issue that changed while the model read is left alone"
run_reset
parked_issue 7
parked_issue 8
park 7 review step-failed:review
park 8 review step-failed:review
jq -c 'map(if .number == 7 then .labels += [{name: "tehas:running"}] else . end)' "$fx/parked.json" >"$fx/now.json"
decide '{"decisions":[{"issue":7,"action":"person","why":"x"},{"issue":8,"action":"person","why":"y"}]}'
t_run "$fix"
t_lacks "$(t_calls gh)" "issue comment 7"
t_contains "$(t_calls gh)" "issue comment 8"
t_contains "$(logline)" "changed=#7"
t_eq "$(find "$home/state/fix" -name 7.json | wc -l)" 0

t_case "an issue cannot be its own precedent, nor one only ever left to a person"
run_reset
parked_issue 7
park 7 review step-failed:review
mkdir -p "$home/state/fix"
echo '{"decisions":[{"at":"2026-09-01T00:00:00Z","action":"person","why":"x"}]}' >"$home/state/fix/7.json"
echo '{"decisions":[{"at":"2026-09-01T00:00:00Z","action":"person","why":"x"}]}' >"$home/state/fix/30.json"
echo '{"decisions":[{"at":"2026-09-01T00:00:00Z","action":"retry","why":"x"}]}' >"$home/state/fix/31.json"
decide '{"decisions":[{"issue":7,"action":"retry","why":"x","precedent":[{"issue":7},{"issue":30}]}]}'
t_run "$fix"
t_contains "$(cat "$T/calls/comment-7.md")" "it named no past ticket the factory could find"
run_reset
parked_issue 7
park 7 review step-failed:review
mkdir -p "$home/state/fix"
echo '{"decisions":[{"at":"2026-09-01T00:00:00Z","action":"retry","why":"x"}]}' >"$home/state/fix/31.json"
decide '{"decisions":[{"issue":7,"action":"retry","why":"x","precedent":[{"issue":31}]}]}'
t_run "$fix"
t_contains "$(t_calls gh)" "--add-label tehas:ready"

t_case "a label GitHub refuses leaves no decision on record, so the next run reads the issue again: exit 1"
run_reset
parked_issue 7
park 7 review step-failed:review
touch "$fx/edit-fails"
decide '{"decisions":[{"issue":7,"action":"retry","why":"x","precedent":[{"issue":40}]}]}'
t_run "$fix"
t_eq "$t_rc" 1
t_contains "$(logline)" "not-labelled=#7"
t_eq "$(find "$home/state/fix" -name 7.json | wc -l)" 0

t_case "a model that leaves no file, a link or no JSON changes nothing: exit 1, its output kept"
for kind in none link junk; do
  run_reset
  parked_issue 7
  park 7 review step-failed:review
  case $kind in
    none) rm -f "$fx/decisions.json" ;;
    link) echo '{"decisions":[]}' >"$T/elsewhere.json"; t_stub docker 'case "$1" in info) cat "$T/docker.info" ;; run) while [ "$#" -gt 0 ]; do case "$2" in *:/fix/out) ln -s "$T/elsewhere.json" "${2%%:/fix/out}/decisions.json" ;; esac; shift; done ;; esac' ;;
    junk) decide 'not json' ;;
  esac
  t_run "$fix"
  t_eq "$t_rc" 1
  t_lacks "$(t_calls gh)" "issue comment"
  t_contains "$t_out" "its output is in $home/logs/fix-model-"
done

t_done
