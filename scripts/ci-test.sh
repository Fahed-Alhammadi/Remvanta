#!/usr/bin/env bash
# Tests scripts/ready.sh and scripts/nightly.sh. A mistake there would let a change in that failed, or leave a night without
# tests, and nobody would see it. Needs bash, git and jq; GitHub's answers are faked.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "${WORK:?}"' EXIT
failed=0
mkdir "$WORK/bin" "$WORK/repo" "$WORK/count" "$WORK/answers"
# Each look takes the next answer: the file NAME.1, NAME.2 ..., and the last one for good. "error" is a failed call.
cat >"$WORK/bin/gh" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
case "$2" in
  "repos/o/r/actions/runs?head_sha=$SHA&event=pull_request&per_page=100") name=ready ;;
  "repos/o/r/actions/workflows/full-apps.yml/runs?branch=main&status=success&per_page=50") name=nights ;;
  repos/o/r/actions/runs/*/jobs*) name="${2#*/runs/}" name="jobs${name%%/*}" ;;
  *) echo "unexpected: $*" >&2; exit 2 ;;
esac
n=$(($(cat "$WORK/count/$name" 2>/dev/null || echo 0) + 1)); echo "$n" >"$WORK/count/$name"
while [ ! -e "$WORK/answers/$name.$n" ]; do n=$((n - 1)); [ "$n" -gt 0 ] || exit 2; done
if [ "$(cat "$WORK/answers/$name.$n")" = error ]; then echo '{"message":"Server Error"}'; exit 1; fi
jq -r "$4" "$WORK/answers/$name.$n"
FAKE
chmod +x "$WORK/bin/gh"
export WORK PATH="$WORK/bin:$PATH" GITHUB_REPOSITORY=o/r SHA=abc REMVANTA_READY_PAUSE=0 REMVANTA_READY_TRIES=6
expect() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "FAIL  $1: want '$2', got '$3'" >&2; cat "$WORK/log" >&2; failed=1; fi; }
fresh() { rm -rf "${WORK:?}/$1"; mkdir "$WORK/$1"; }

# --- ready: "ID WORKFLOW STATUS CONCLUSION" for each run, one argument for each look
ready() { # NAME WANT LOOK...
  local name="$1" want="$2" got=no n=0 look
  shift 2
  fresh answers; fresh count
  for look in "$@"; do
    n=$((n + 1))
    if [ "$look" = error ]; then echo error >"$WORK/answers/ready.$n"; continue; fi
    jq -Rn '[inputs | select(. != "") | split(" ") | {id: (.[0] | tonumber), workflow_id: .[1], name: .[1], path: ".github/workflows/\(.[1]).yml", status: .[2], conclusion: .[3]}] | {workflow_runs: .}' \
      <<<"$look" >"$WORK/answers/ready.$n"
  done
  if bash "$HERE/ready.sh" >"$WORK/log" 2>&1; then got=yes; fi
  expect "ready: $name" "$want" "$got"
}
SELF="9 ready in_progress null"
ready "everything passed" yes "$SELF"$'\n''1 server completed success'$'\n''2 texts completed success'
ready "nothing else starts" yes "$SELF"
ready "one failed" no "$SELF"$'\n''1 server completed failure'$'\n''2 texts completed success'
ready "one was cancelled" no "$SELF"$'\n''1 server completed cancelled'
ready "one ran out of time" no "$SELF"$'\n''1 server completed timed_out'
ready "one waits for a person" no "$SELF"$'\n''1 server completed action_required'
ready "one fails while another runs" no "$SELF"$'\n''1 server in_progress null'$'\n''2 texts completed failure'
ready "it waits, and then it passed" yes "$SELF"$'\n''1 server queued null' "$SELF"$'\n''1 server in_progress null' "$SELF"$'\n''1 server completed success'
ready "it waits, and then it failed" no "$SELF"$'\n''1 server in_progress null' "$SELF"$'\n''1 server completed failure'
ready "one that shows up late is seen" no "$SELF" "$SELF"$'\n''1 server in_progress null' "$SELF"$'\n''1 server completed failure'
ready "started again: the newest run counts" yes "$SELF"$'\n''1 server completed failure'$'\n''3 server completed success'
ready "and not the older one" no "$SELF"$'\n''1 server completed success'$'\n''3 server completed failure'
ready "no answer for a moment" yes error "$SELF"$'\n''1 server completed success'
ready "never an answer" no error
ready "it never ends" no "$SELF"$'\n''1 server in_progress null'

# --- nightly
fresh answers
cd "$WORK/repo"
g() { git -c user.name=test -c user.email=test@example.com -c commit.gpgsign=false "$@"; }
g init -q -b main .
commit() { mkdir -p "$(dirname "$1")"; echo "$RANDOM$RANDOM" >>"$1"; g add -A; g commit -qm x; g rev-parse HEAD; }
export GITHUB_OUTPUT="$WORK/out" GITHUB_EVENT_NAME=schedule
night() { # NAME WANT
  : >"$GITHUB_OUTPUT"; fresh count
  bash "$HERE/nightly.sh" apps >"$WORK/log" 2>&1 || echo "failed" >"$GITHUB_OUTPUT"
  expect "night: $1" "yes=$2" "$(cat "$GITHUB_OUTPUT")"
}
runs() { jq -n '$ARGS.positional as $all | {workflow_runs: [range(0; $all | length; 2) | {id: ($all[.] | tonumber), head_sha: $all[. + 1]}]}' --args "$@" >"$WORK/answers/nights.1"; }
jobs() { jq -n --arg all "$2" '($all | split(" ")) as $all | {total_count: ($all | length), jobs: [$all[] | {conclusion: .}]}' >"$WORK/answers/jobs$1.1"; }
A="$(commit core/a.rs)"
jobs 1 "success success"; jobs 2 "success skipped"; jobs 3 "success success"
runs 1 "$A"
night "nothing changed" false
commit Website/index.html >/dev/null; commit server/a.go >/dev/null
night "only other parts changed" false
B="$(commit apps/desktop/x.ts)"
night "the app changed" true
runs 2 "$B" 1 "$A"
night "a night in which nothing ran is no proof" true
runs 3 "$B" 2 "$A" 1 "$A"
night "the newest full one counts" false
commit .github/workflows/app-linux.yml >/dev/null
night "a workflow changed" true
runs 1 0123456789012345678901234567890123456789
night "the commit is not known here" true
jq -n '{workflow_runs: []}' >"$WORK/answers/nights.1"
night "it never passed" true
echo error >"$WORK/answers/nights.1"
night "no answer" true
runs 1 "$B"; echo error >"$WORK/answers/jobs1.1"
night "no answer about the jobs" true
jobs 1 "success"; GITHUB_EVENT_NAME=workflow_dispatch
night "by hand" true

[ "$failed" = 0 ] || { echo "ci test failed" >&2; exit 1; }
echo "ci test passed"
