#!/usr/bin/env bash
# Tests scripts/parts.sh, ready.sh, sessions.sh and nightly.sh. A mistake there would let a change in that failed, or leave a night without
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
  "repos/o/r/actions/workflows/full-server.yml/runs?head_sha="*"&per_page=100") name="server${2#*head_sha=}" name="${name%%&*}" ;;
  "repos/o/r/actions/workflows/full-apps.yml/runs?head_sha="*"&per_page=100") name="apps${2#*head_sha=}" name="${name%%&*}" ;;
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
export WORK PATH="$WORK/bin:$PATH" GITHUB_REPOSITORY=o/r
expect() { if [ "$2" = "$3" ]; then echo "ok    $1"; else echo "FAIL  $1: want '$2', got '$3'" >&2; cat "$WORK/log" >&2; failed=1; fi; }
fresh() { rm -rf "${WORK:?}/$1"; mkdir "$WORK/$1"; }

# --- parts
PARTS="$(sed -nE 's/^CHANGE="(.*)"$/\1/p' "$HERE/parts.sh")"
belongs() { # FILE PART...
  local file="$1" one got=
  shift
  for one in $PARTS full_server full_apps; do if [ -n "$(bash "$HERE/parts.sh" "$one" <<<"$file")" ]; then got="$got $one"; fi; done
  : >"$WORK/log"
  expect "parts: $file" "$*" "${got# }"
}
belongs server/internal/api/users.go server full_server
belongs server/go.sum server audit_server full_server
belongs apps/console/src/pages/users.tsx server full_server
for file in app.css tokens.css icons.tsx chevron.svg tick.svg; do belongs "apps/console/src/$file" server app_linux full_server full_apps; done
belongs contracts/openapi.yaml server app_linux texts full_server full_apps
belongs core/crates/engine/src/runtime.rs app_linux full_apps
belongs core/crates/engine/src/windows.rs app_windows full_apps
belongs apps/desktop/src-tauri/src/service/win.rs app_windows full_apps
belongs apps/desktop/src-tauri/macos/Native.swift app_mac full_apps
belongs core/Cargo.lock app_linux audit_apps full_apps
belongs Website/index.html texts
belongs README.md texts
belongs CHANGELOG.md texts full_apps
belongs scripts/lib/go.sh server texts scripts full_server full_apps
belongs .github/workflows/pages.yml scripts
belongs .github/workflows/server.yml scripts full_server
belongs .github/workflows/app-mac.yml scripts full_apps
belongs .github/workflows/sessions.yml scripts full_server full_apps
belongs scripts/check-links.py texts
belongs scripts/release.sh texts scripts
belongs scripts/e2e-tunnel.sh texts scripts full_server full_apps
belongs scripts/lib/a-new-one.py texts full_server full_apps
belongs xserver/a.go
: >"$WORK/out"
printf 'server/a.go\nREADME.md\n' | GITHUB_OUTPUT="$WORK/out" bash "$HERE/parts.sh" all 2>"$WORK/log"
expect "parts: every part gets an answer" "server=true app_linux=false app_windows=false app_mac=false audit_server=false audit_apps=false texts=true scripts=false" "$(paste -sd' ' - <"$WORK/out")"
expect "parts: a change without files is refused" refused "$(GITHUB_OUTPUT="$WORK/out" bash "$HERE/parts.sh" all </dev/null 2>"$WORK/log" || echo refused)"
expect "parts: a name that git puts in quotes is refused" refused "$(echo '"server/a\"b.go"' | GITHUB_OUTPUT="$WORK/out" bash "$HERE/parts.sh" all 2>"$WORK/log" || echo refused)"
# A part that the workflow forgets would never be tested.
FLOW="$HERE/../.github/workflows/pull-request.yml"
expect "pull-request.yml waits for every part" "which $PARTS" "$(sed -nE 's/^    needs: \[(which, .*)\]$/\1/p' "$FLOW" | tr -d ',')"
for one in $PARTS; do
  expect "pull-request.yml tests $one" "1 1 1" "$(for line in "      $one: \${{ steps.look.outputs.$one }}" "    if: needs.which.outputs.$one == 'true'" "    uses: ./.github/workflows/${one//_/-}.yml"; do grep -cxF "$line" "$FLOW"; done | paste -sd' ' -)"
done

# --- ready: "PART ASKED RESULT" for each job
ready() { # NAME WANT WHICH JOB...
  local name="$1" want="$2" which="$3" got=no
  shift 3
  NEEDS="$(jq -n --arg which "$which" '[$ARGS.positional[] | split(" ")] as $jobs
    | {which: {result: $which, outputs: ($jobs | map(select(.[1] != "-") | {(.[0]): .[1]}) | add // {})}}
      + ($jobs | map(select(.[2] != "-") | {(.[0]): {result: .[2], outputs: {}}}) | add // {})' --args "$@")"
  if NEEDS="$NEEDS" bash "$HERE/ready.sh" >"$WORK/log" 2>&1; then got=yes; fi
  expect "ready: $name" "$want" "$got"
}
ready "what had to run passed" yes success "server true success" "texts false skipped"
ready "nothing had to run" yes success "server false skipped" "texts false skipped"
ready "one failed" no success "server true failure" "texts true success"
ready "one was cancelled" no success "server true cancelled"
ready "one had to run and was skipped" no success "server true skipped" "texts true success"
ready "one ran that nobody asked for" no success "server false success"
ready "the first job failed, so all others are skipped" no failure "server - skipped" "texts - skipped"
ready "the first job was cancelled" no cancelled "server false skipped"
ready "a part got no answer" no success "server  skipped" "texts true success"
ready "a part has no job" no success "server true -" "texts true success"
ready "a job is no part" no success "server - skipped" "texts true success"
ready "there are no jobs" no success

# --- nightly
fresh answers
cd "$WORK/repo"
g() { git -c user.name=test -c user.email=test@example.com -c commit.gpgsign=false "$@"; }
g init -q -b main .
commit() { mkdir -p "$(dirname "$1")"; echo "$RANDOM$RANDOM" >>"$1"; g add -A; g commit -qm x; g rev-parse HEAD; }
export GITHUB_OUTPUT="$WORK/out" GITHUB_EVENT_NAME=schedule
night() { # NAME WANT [SESSIONS]
  : >"$GITHUB_OUTPUT"; fresh count
  bash "$HERE/nightly.sh" apps >"$WORK/log" 2>&1 || echo "failed" >"$GITHUB_OUTPUT"
  expect "night: $1" "yes=$2 sessions=${3:-$2}" "$(paste -sd' ' - <"$GITHUB_OUTPUT")"
}
runs() { jq -n '$ARGS.positional as $all | {workflow_runs: [range(0; $all | length; 2) | {id: ($all[.] | tonumber), head_sha: $all[. + 1]}]}' --args "$@" >"$WORK/answers/nights.1"; }
jobs() { jq -n --arg all "$2" '($all | split(" ")) as $all | {total_count: ($all | length), jobs: [$all[] | split(":") | {conclusion: .[-1], name: (if length > 1 then .[0] | gsub("_"; " ") else "a job" end)}]}' >"$WORK/answers/jobs$1.1"; }
sessions() { jq -n --arg id "$3" '{workflow_runs: [{id: ($id | tonumber)}]}' >"$WORK/answers/$1$2.1"; } # PART COMMIT RUN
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

# The session tests are in the full test of both parts, and once for a commit is enough.
GITHUB_EVENT_NAME=schedule; H="$(g rev-parse HEAD)"
sessions server "$H" 7; jobs 7 "sessions_/_one:success sessions_/_two:success server:failure"
night "the sessions passed for this commit in the other full test" true false
jobs 7 "sessions_/_one:success sessions_/_two:failure"
night "not all of them passed" true
jobs 7 "sessions_/_one:success sessions_/_two:null"
night "one of them still runs" true
jobs 7 "sessions:skipped server:success"
night "they were left out there too" true
echo error >"$WORK/answers/jobs7.1"
night "no answer about them" true
runs 1 "$H"; jobs 1 "success success sessions:skipped"
jobs 7 "sessions_/_one:success sessions_/_two:success"
night "the last full one left them out, and they passed elsewhere" false
jobs 7 "sessions_/_one:success sessions_/_two:failure"
night "the last full one left them out, and they did not pass elsewhere" true
jobs 1 "success success mac:skipped"; jobs 7 "sessions_/_one:success"
night "another job was left out" true false

[ "$failed" = 0 ] || { echo "ci test failed" >&2; exit 1; }
echo "ci test passed"
