#!/usr/bin/env bash
# The one check a merge waits for. Each product has a workflow of its own, and GitHub starts only those whose files changed. This looks
# which ones the change needs (scripts/parts.sh, not what GitHub happened to start), waits until they have ended, and passes when all passed.
#
#   COMMIT=<head of the pull request> scripts/ready.sh <files
#
# Used by .github/workflows/ready.yml. Reads GITHUB_REPOSITORY and GITHUB_RUN_ID. Tested by scripts/ci-test.sh. Needs bash and gh.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
PAUSE="${REMVANTA_READY_PAUSE:-30}" # seconds between two looks
START="${REMVANTA_READY_START:-300}" # seconds in which a workflow has to appear
refuse() { echo "::error::Not ready to merge: $*"; exit 1; }
[[ "${COMMIT:-}" =~ ^[0-9a-f]{40}$ ]] || refuse "this is no commit: '${COMMIT:-}'"

files="$(cat)"
out="$(mktemp)"
trap 'rm -f "$out"' EXIT
GITHUB_OUTPUT="$out" "$HERE/parts.sh" all <<<"$files" || refuse "the changed files cannot be sorted"
parts="$(sed -n 's/=true$//p' "$out")"
needed="$(for part in $parts; do case "$part" in (app_*) echo app.yml ;; (*) echo "${part//_/-}.yml" ;; esac; done | sort -u)"
echo "Needed: ${needed//$'\n'/, }"

errors=0
while :; do
  # The newest run of each workflow for this commit. A failed one that was run again keeps its number and its time. Runs from before this
  # one's own time do not count: the same commit has older ones when a pull request was closed and opened again, on another main.
  if ! since="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID" --jq '.created_at | fromdate - 60')" || ! [[ "$since" =~ ^[0-9]+$ ]] ||
    ! runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs?head_sha=$COMMIT&event=pull_request&per_page=100" --jq '
    [.workflow_runs[] | select((.created_at | fromdate) >= '"$since"') | {flow: (.path | split("@")[0] | split("/") | last), id, status, conclusion}]
    | group_by(.flow) | map(max_by(.id))[] | select(.flow != "ready.yml") | "\(.flow) \(.id) \(.status) \(.conclusion)"')"; then
    errors=$((errors + 1))
    [ "$errors" -lt 10 ] || refuse "GitHub does not say how the workflows ended"
    sleep "$PAUSE"
    continue
  fi
  errors=0 waiting=
  # Also one that started although it is not needed: it must not have failed.
  while read -r flow run state end; do
    [ -n "$flow" ] || continue
    if [ "$state" != completed ]; then waiting="$waiting $flow"; elif [ "$end" != success ]; then
      refuse "$flow ended with $end: https://github.com/$GITHUB_REPOSITORY/actions/runs/$run. Run only its failed jobs again: when they pass, this check looks again by itself."
    fi
  done <<<"$runs"
  for flow in $needed; do
    grep -q "^$flow " <<<"$runs" && continue
    [ "$SECONDS" -lt "$START" ] || refuse "$flow is needed and never started"
    waiting="$waiting $flow"
  done
  [ -n "$waiting" ] || break
  sleep "$PAUSE"
done

# The workflow of the app chooses its systems itself. Green with a system left out would be no test of it.
case "$needed" in *app.yml*)
  run="$(sed -n 's/^app\.yml \([0-9]*\) .*/\1/p' <<<"$runs")"
  jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" --jq '.jobs[] | "\(.conclusion) \(.name)"')" || refuse "GitHub does not say which systems were tested"
  for part in $parts; do
    case "$part" in app_linux) system=Linux ;; app_windows) system=Windows ;; app_mac) system=Mac ;; *) continue ;; esac
    mine="$(grep -E "^[a-z_]+ $system: " <<<"$jobs" || true)"
    if [ -z "$mine" ] || grep -qv '^success ' <<<"$mine"; then refuse "the app was not tested on $system"; fi
  done ;;
esac
echo "Ready to merge."
