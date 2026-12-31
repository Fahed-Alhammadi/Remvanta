#!/usr/bin/env bash
# Tests scripts/parts.sh, ready.sh, proof.sh and nightly.sh, and that the workflows fit them. A mistake there would let a change in that
# failed, or leave a night without tests, and nobody would see it. Needs bash, git and jq; GitHub's answers are faked.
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
  "repos/o/r/actions/workflows/nightly.yml/runs?head_sha="*"&per_page=100") name="${2#*head_sha=}" name="at${name%%&*}" ;;
  "repos/o/r/actions/workflows/nightly.yml/runs?branch=main&per_page=100") name=nights ;;
  "repos/o/r/actions/runs?head_sha=$COMMIT&event=pull_request&per_page=100") name=change ;;
  repos/o/r/actions/runs/900) name=own ;;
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
belongs .github/workflows/app.yml scripts full_apps
belongs .github/workflows/nightly.yml scripts full_server full_apps
belongs .github/workflows/ready.yml scripts
belongs scripts/proof.sh texts scripts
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

# --- the workflows fit the parts
FLOWS="$HERE/../.github/workflows"
flow_of() { case "$1" in app_*) echo app.yml ;; *) echo "${1//_/-}.yml" ;; esac; }
paths_of() { sed -n '/^  pull_request:/,/^  [a-z_]*:.*call/p;' "$FLOWS/$1" | sed -nE 's/^      - "(.*)"$/\1/p'; }
# As GitHub reads them: the last one that fits decides, "!" takes out. Only names and "**", which mean the same in bash.
starts() { # WORKFLOW, files on stdin
  local file one yes patterns=()
  while read -r one; do patterns+=("$one"); done < <(paths_of "$1")
  while read -r file; do
    yes=
    for one in "${patterns[@]}"; do
      # shellcheck disable=SC2053 # a pattern on purpose
      case "$one" in !*) if [[ "$file" == ${one#!} ]]; then yes=; fi ;; *) if [[ "$file" == $one ]]; then yes=1; fi ;; esac
    done
    if [ -n "$yes" ]; then echo "$file"; fi
  done
}
{
  git -C "$HERE/.." ls-files
  printf '%s\n' core/proof/new.rs core/new.rs apps/desktop/windows/service-test.ps1 docs/a/b.md new.md a/b/new.sh xserver/a.go server.go \
    scripts/lib/new.py .github/workflows/new.yml apps/console/src/new.css Dockerfile.old LICENSE.md
} | sort -u >"$WORK/files"
expect "there are files to compare" yes "$([ "$(wc -l <"$WORK/files")" -gt 500 ] && echo yes || echo no)"
flows="$(for one in $PARTS; do flow_of "$one"; done | sort -u)"
for flow in $flows; do
  for one in $PARTS; do if [ "$(flow_of "$one")" = "$flow" ]; then bash "$HERE/parts.sh" "$one" <"$WORK/files"; fi; done | sort -u >"$WORK/want"
  starts "$flow" <"$WORK/files" | sort -u >"$WORK/got"
  diff "$WORK/want" "$WORK/got" >"$WORK/log" || true
  expect "$flow starts for its parts and nothing else" "" "$(cat "$WORK/log")"
  expect "$flow has patterns this test can read" "" "$(paths_of "$flow" | sed 's/\*\*//g' | grep '[*?+[]' || true)"
  expect "$flow has something to start it" yes "$([ -s "$WORK/want" ] && echo yes || echo no)"
done
expect "no other workflow tests a pull request" "$(printf '%s\nready.yml\n' "$flows" | sort)" "$(cd "$FLOWS" && grep -l '^  pull_request:' ./*.yml | sed 's|^\./||' | sort)"
expect "ready-again.yml knows them all" "$(for flow in $flows; do sed -n 's/^name: //p' "$FLOWS/$flow"; done | sort)" \
  "$(sed -nE 's/^    workflows: \[(.*)\].*/\1/p' "$FLOWS/ready-again.yml" | sed 's/, /\n/g' | sort)"
# One system that fails stops no other, and only it is run again.
expect "no job of the app waits for another system" "    needs: which" "$(grep '^    needs:' "$FLOWS/app.yml" | sort -u)"
expect "every matrix goes on when one of it fails" "$(cat "$FLOWS"/*.yml | grep -c '^      matrix:')" "$(cat "$FLOWS"/*.yml | grep -c '^      fail-fast: false')"
# The systems of the app: each has jobs, each job asks for its own system, and ready.sh knows them by the first word of their names.
for one in "app_linux Linux" "app_windows Windows" "app_mac Mac"; do
  read -r part system <<<"$one"
  expect "app.yml: the jobs of $system" "1 2 2" "$(for line in "^      $part: \\\${{ steps\\.look\\.outputs\\.$part }}\$" "^    name: \"$system: " "^    if: needs\\.which\\.outputs\\.$part == 'true'\$"; do grep -c "$line" "$FLOWS/app.yml"; done | paste -sd' ' -)"
done
expect "app.yml: every job but the first belongs to a system" 7 "$(sed -n '/^jobs:/,$p' "$FLOWS/app.yml" | grep -cE '^  [a-z-]+:$')"
# proof.sh wants every job of the server and of the app, by the beginning of its name.
for one in "server server" "app app" "sessions sessions" "audit_server audit-server" "audit_apps audit-apps"; do
  read -r name file <<<"$one"
  got="$(sed -nE 's/^    name: "?([^"]*)"?$/\1/p' "$FLOWS/$file.yml" | grep -vx "Which systems" || true)"
  want="$(eval "$(sed -n '/^names() {/,/^}/p' "$HERE/proof.sh")"; names "$name")"
  expect "proof.sh knows the jobs of $file.yml" "$want" "$(paste -d'|' <(echo "$want") <(echo "$got") | while IFS='|' read -r begin full; do if [ -n "$begin" ] && [[ "$full" == "$begin"* ]]; then echo "$begin"; else echo "$full?"; fi; done)"
done
# And the jobs of the night by these.
for one in "server server" "app app" "sessions sessions" "audit_server audit-server" "audit_apps audit-apps"; do
  read -r name file <<<"$one"
  expect "nightly.yml: $name" "uses: ./.github/workflows/$file.yml" "$(sed -n "/^  $name:\$/,/uses:/p" "$FLOWS/nightly.yml" | sed -n 's/^    \(uses: .*\)/\1/p')"
done
expect "nightly.yml: the result waits for all" "    needs: [needed, server, app, sessions, audit_server, audit_apps]" "$(grep '^    needs: \[' "$FLOWS/nightly.yml")"

# What the last job of the night does, with the words GitHub gives it.
sed -n '/^  result:/,$p' "$FLOWS/nightly.yml" | sed -n '/^        run: |/,$p' | sed '1d; s/^          //' >"$WORK/result.sh"
result() { # NAME WANT RESULT ISSUES
  local got=green
  # shellcheck disable=SC2016 # for the fake, not for here
  printf '#!/usr/bin/env bash\n[ "$2" != list ] && echo "$*" >>"$WORK/issues"; exit 0\n' >"$WORK/hub/gh"; : >"$WORK/issues"
  NEEDS="{\"needed\": {\"result\": \"success\"}, \"server\": {\"result\": \"skipped\"}, \"app\": {\"result\": \"$3\"}}" GITHUB_EVENT_NAME=schedule \
    GITHUB_SERVER_URL=x GITHUB_RUN_ID=1 PATH="$WORK/hub:$PATH" bash -e "$WORK/result.sh" >"$WORK/log" 2>&1 || got=red
  expect "result of the night: $1" "$2 $4" "$got $(grep -c 'failed (apps)' "$WORK/issues" || true)"
}
mkdir "$WORK/hub"; touch "$WORK/hub/gh"; chmod +x "$WORK/hub/gh"
result "the apps passed" green success 0
result "the apps failed" red failure 1
result "there was no free Mac" red abandoned 0
result "it was cancelled" red cancelled 0

# --- ready
export COMMIT=cccccccccccccccccccccccccccccccccccccccc REMVANTA_READY_PAUSE=0 GITHUB_RUN_ID=900
echo '{"created_at": "2026-12-31T10:00:00Z"}' >"$WORK/answers/own.1"
change() { # LOOK "FLOW ID STATUS CONCLUSION"...
  local look="$1"
  shift
  jq -n '{workflow_runs: [$ARGS.positional[] | split(" ") | {path: ".github/workflows/\(.[0]).yml", id: (.[1] | tonumber), status: .[2], conclusion: (if .[3] == "-" then null else .[3] end), created_at: "2026-12-31T\(.[4] // "10:00:01")Z"}]}' --args "$@" >"$WORK/answers/change.$look"
}
ready() { # NAME WANT FILES [SECONDS A WORKFLOW HAS TO START]
  local got=no
  fresh count
  if printf '%s\n' "$3" | REMVANTA_READY_START="${4:-0}" bash "$HERE/ready.sh" >"$WORK/log" 2>&1; then got=yes; fi
  expect "ready: $1" "$2" "$got"
}
APP=core/a.rs WIN=core/crates/engine/src/windows.rs GO=server/a.go
change 1 "server 1 completed success" "ready 9 in_progress -"
ready "what was needed passed" yes "$GO"
ready "a needed one never started" no "$GO"$'\n'README.md
change 1 "ready 9 in_progress -"
ready "nothing is needed" yes .gitignore
change 1 "server 1 completed failure"
ready "it failed" no "$GO"
change 1 "server 1 completed cancelled"
ready "it was cancelled" no "$GO"
change 1 "server 1 completed skipped"
ready "it was skipped" no "$GO"
change 1 "server 1 completed success" "texts 2 completed failure"
ready "one that was not needed failed" no "$GO"
change 1 "server 1 completed failure" "server 3 completed success"
ready "the newest run counts" yes "$GO"
change 1 "server 1 completed success" "server 3 completed failure"
ready "also when it is the bad one" no "$GO"
change 1 "server 1 completed success"; change 2 "server 1 completed success" "texts 2 queued -"; change 3 "server 1 completed success" "texts 2 completed success"
ready "one starts late and ends later" yes "$GO"$'\n'README.md 60
change 3 "server 1 completed success" "texts 2 completed failure"
ready "one starts late and fails" no "$GO"$'\n'README.md 60
rm "$WORK"/answers/change.*; change 1 "server 1 completed success 09:00:00"
ready "an old run of the same commit is no proof" no "$GO"
change 2 "server 1 completed success 09:00:00" "server 5 completed failure"
ready "the old one passed, the new one fails" no "$GO" 60
change 1 "server 1 completed cancelled 09:00:00"; change 2 "server 1 completed cancelled 09:00:00" "server 5 completed success 09:59:50"
ready "the old one was cancelled, the new one passes" yes "$GO" 60
rm "$WORK"/answers/change.*; echo error >"$WORK/answers/change.1"; change 2 "server 1 completed success"
ready "no answer once" yes "$GO"
rm "$WORK"/answers/change.2
ready "never an answer" no "$GO"
ready "no files" no ""
change 1 "app 5 completed success"
app() { jq -n '{jobs: [$ARGS.positional[] | split("=") | {name: .[0], conclusion: .[1]}]}' --args "$@" >"$WORK/answers/jobs5.1"; }
app "Which systems=success" "Linux: core=success" "Linux: app=success" "Windows: core=skipped"
ready "the app was tested on the system it needs" yes "$APP"
ready "a system it needs was left out" no "$APP"$'\n'"$WIN"
app "Which systems=success" "Linux: core=success" "Linux: app=success"
ready "a system it needs has no job" no "$WIN"
echo error >"$WORK/answers/jobs5.1"
ready "no answer about the systems" no "$APP"

# --- proof and nightly
fresh answers
cd "$WORK/repo"
g() { git -c user.name=test -c user.email=test@example.com -c commit.gpgsign=false "$@"; }
g init -q -b main .
commit() { mkdir -p "$(dirname "$1")"; echo "$RANDOM$RANDOM" >>"$1"; g add -A; g commit -qm x; g rev-parse HEAD; }
at() { local commit="$1"; shift; jq -n '{workflow_runs: [$ARGS.positional[] | {id: tonumber}]}' --args "$@" >"$WORK/answers/at$commit.1"; } # COMMIT RUN...
jobs() { local run="$1"; shift; jq -n '[$ARGS.positional[] | split("=") | {name: .[0], conclusion: (if .[1] == "-" then null else .[1] end)}] | {total_count: length, jobs: .}' --args "$@" >"$WORK/answers/jobs$run.1"; }
SERVER=("server / Server=success" "server / Web console=success" "server / Image=success" "audit_server / Dependency audit (server)=success") SESSIONS="sessions / A browser controls=success"
SYSTEMS=("app / Linux: core (a)=success" "app / Linux: app=success" "app / Windows: core=success" "app / Windows: app=success" "app / Mac: core=success")
APPS=("app / Which systems=success" "${SYSTEMS[@]}" "app / Mac: app=success" "audit_apps / Dependency audit (apps)=success")
A="$(commit core/a.rs)"
proof() { # NAME PART WANT
  local state=0
  fresh count
  bash "$HERE/proof.sh" "$2" "$A" >"$WORK/log" 2>&1 || state=$?
  expect "proof: $1" "$3" "$state"
}
at "$A" 1; jobs 1 "needed=success" "${SERVER[@]}" "$SESSIONS" "app=skipped" "audit_apps=skipped" "Result=success"
proof "everything of the server passed" server 0
proof "that says nothing about the apps" apps 1
jobs 1 "${SERVER[@]}" "$SESSIONS" "${APPS[@]}"
proof "both passed: the server" server 0
proof "both passed: the apps" apps 0
jobs 1 "${SERVER[@]}" "$SESSIONS" "${SYSTEMS[@]}" "app / Mac: app=failure" "${APPS[7]}" "Result=failure"
proof "the apps failed, and the server does not mind" server 0
proof "one system failed" apps 1
jobs 1 "$SESSIONS" "app / Which systems=success" "${APPS[7]}"
proof "the run has just begun, and no system is named yet" apps 1
jobs 1 "$SESSIONS" "${SYSTEMS[@]}" "${APPS[7]}"
proof "one job of a system is not named yet" apps 1
jobs 1 "$SESSIONS" "server / Server=success" "${SERVER[3]}"
proof "only one job of the server is named" server 1
for bad in skipped cancelled failure -; do
  jobs 1 "server / Server=success" "server / Image=success" "${SERVER[3]}" "$SESSIONS" "server / Web console=$bad"
  proof "one job of it is $bad" server 1
  jobs 1 "${SERVER[@]}" "$SESSIONS" "server / another=$bad"
  proof "a job nobody asked for is $bad" server 1
done
jobs 1 "${SERVER[@]}" "sessions=skipped"
proof "the sessions were left out" server 1
at "$A" 2 1; jobs 2 "$SESSIONS" "server / Server=failure"
proof "the sessions passed in another run of the same commit" server 0
jobs 1 "${SERVER[@]:0:3}" "$SESSIONS"; at "$A" 1
proof "the audit is missing" server 1
jobs 1 "${SERVER[@]}" "$SESSIONS"; jq '.total_count = 200' "$WORK/answers/jobs1.1" >"$WORK/new" && mv "$WORK/new" "$WORK/answers/jobs1.1"
proof "not all jobs are in the answer" server 1
at "$A"
proof "it never ran" server 1
echo error >"$WORK/answers/at$A.1"
proof "no answer" server 2
at "$A" 1; echo error >"$WORK/answers/jobs1.1"
proof "no answer about the jobs" server 2
expect "proof: no commit" 64 "$(bash "$HERE/proof.sh" server main 2>/dev/null || echo $?)"

export GITHUB_OUTPUT="$WORK/out" GITHUB_EVENT_NAME=schedule
night() { # NAME SERVER APPS
  : >"$GITHUB_OUTPUT"; fresh count
  bash "$HERE/nightly.sh" >"$WORK/log" 2>&1 || echo "failed" >"$GITHUB_OUTPUT"
  expect "night: $1" "server=$2 apps=$3" "$(paste -sd' ' - <"$GITHUB_OUTPUT")"
}
nights() { jq -n '{workflow_runs: [$ARGS.positional[] | {head_sha: .}]}' --args "$@" >"$WORK/answers/nights.1"; } # COMMIT..., newest first
nights "$A"; jobs 1 "${SERVER[@]}" "$SESSIONS" "${APPS[@]}"
night "nothing changed" false false
commit Website/index.html >/dev/null
night "only the website changed" false false
B="$(commit server/a.go)"
night "the server changed" true false
at "$B" 2; jobs 2 "${SERVER[@]}" "$SESSIONS" "app=skipped" "audit_apps=skipped"; nights "$B" "$B" "$A"
night "each part has a last time of its own" false false
jobs 2 "server / Server=failure" "$SESSIONS" "app=skipped"
night "it failed, so it runs again" true false
jobs 2 "${SERVER[@]}" "$SESSIONS" "app=skipped"
commit contracts/a.json >/dev/null
night "what both need changed" true true
C="$(commit .github/workflows/app.yml)"; at "$C" 3; jobs 3 "${SERVER[@]}" "$SESSIONS" "${SYSTEMS[@]}" "app / Mac: app=cancelled" "${APPS[7]}"; nights "$C" "$B" "$A"
night "there was no free Mac" false true
D=0123456789012345678901234567890123456789; at "$D" 1; nights "$D"
night "the commit is not known here" true true
nights
night "it never passed" true true
echo error >"$WORK/answers/nights.1"
night "no answer" true true
nights "$C"; echo error >"$WORK/answers/jobs3.1"
night "no answer about the jobs" true true
GITHUB_EVENT_NAME=workflow_dispatch
export PART=all; night "by hand" true true
PART=server night "by hand, the server" true false
PART=apps night "by hand, the apps" false true
: >"$GITHUB_OUTPUT"; expect "night: by hand, a part that does not exist" 64 "$(PART=x bash "$HERE/nightly.sh" 2>/dev/null || echo $?)"

[ "$failed" = 0 ] || { echo "ci test failed" >&2; exit 1; }
echo "ci test passed"
