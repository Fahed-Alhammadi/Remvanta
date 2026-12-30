#!/usr/bin/env bash
# Whether the full test of a part has to run tonight: only when something of that part changed since the last time
# every job of it passed. Started by hand it always runs.
#
#   scripts/nightly.sh server|apps      writes yes=true or yes=false to GITHUB_OUTPUT, and the same for sessions=:
#                                       false when the session tests passed for this commit already (scripts/sessions.sh)
#
# Which files belong to a part: scripts/parts.sh. Used by .github/workflows/full-server.yml and full-apps.yml. When in doubt it says yes. Tested by scripts/ci-test.sh.
# Needs bash, git with the whole history, and gh.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
PART="${1:?usage: scripts/nightly.sh server|apps}"
case "$PART" in server | apps) ;; *) echo "there is no part '$PART'" >&2 && exit 64 ;; esac
say() {
  local sessions="$1"
  echo "$2"
  if [ "$1" = true ] && "$HERE/sessions.sh" "$(git rev-parse HEAD)"; then sessions=false; fi
  printf 'yes=%s\nsessions=%s\n' "$1" "$sessions" >>"$GITHUB_OUTPUT"
  exit 0
}

[ "$GITHUB_EVENT_NAME" = schedule ] || say true "Started by hand: everything runs."
runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/full-$PART.yml/runs?branch=main&status=success&per_page=50" \
  --jq '.workflow_runs[] | "\(.id) \(.head_sha)"')" || say true "GitHub does not say when it last passed."
while read -r run sha; do
  [[ "$run $sha" =~ ^[0-9]+\ [0-9a-f]{40}$ ]] || continue
  # A night with nothing to do is green too, but its jobs were skipped.
  # Only the session tests may be missing, when they passed for the same commit elsewhere.
  jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" \
    --jq '"\(.total_count) \([.jobs[] | select(.conclusion == "success")] | length) \([.jobs[] | select(.conclusion == "skipped" and .name == "sessions")] | length)"')" || say true "GitHub does not say what run $run did."
  read -r all passed left <<<"$jobs"
  [ "$all" = $((passed + left)) ] && [ "$passed" -gt 1 ] || continue
  [ "$left" = 0 ] || "$HERE/sessions.sh" "$sha" >/dev/null || continue
  files="$(git -c core.quotePath=false diff --name-only --no-renames "$sha" HEAD 2>/dev/null)" || say true "The commit of run $run is not in this history."
  changed="$("$HERE/parts.sh" "full_$PART" <<<"$files")" || say true "Not every file can be sorted."
  [ -z "$changed" ] || say true "Changed since run $run passed:"$'\n'"$changed"
  say false "Nothing of this part changed since run $run passed."
done <<<"$runs"
say true "It never passed with every job."
