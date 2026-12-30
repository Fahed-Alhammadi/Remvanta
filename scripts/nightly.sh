#!/usr/bin/env bash
# Whether the full test of a part has to run tonight: only when something of that part changed since the last time
# every job of it passed. Started by hand it always runs.
#
#   scripts/nightly.sh server|apps      writes yes=true or yes=false to GITHUB_OUTPUT
#
# Used by .github/workflows/full-server.yml and full-apps.yml. When in doubt it says yes. Tested by scripts/ci-test.sh.
# Needs bash, git with the whole history, and gh.
set -euo pipefail

PART="${1:?usage: scripts/nightly.sh server|apps}"
case "$PART" in
  server) OWN='^(server/|apps/console/|contracts/|docker/|scripts/|\.github/workflows/|Dockerfile$|\.dockerignore$|docker-compose\.yaml$|\.env\.example$)' ;;
  apps) OWN='^(core/|apps/desktop/|contracts/|scripts/|\.github/workflows/)' ;;
  *) echo "there is no part '$PART'" >&2 && exit 64 ;;
esac
say() { echo "$2" && echo "yes=$1" >>"$GITHUB_OUTPUT" && exit 0; }

[ "$GITHUB_EVENT_NAME" = schedule ] || say true "Started by hand: everything runs."
runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/full-$PART.yml/runs?branch=main&status=success&per_page=50" \
  --jq '.workflow_runs[] | "\(.id) \(.head_sha)"')" || say true "GitHub does not say when it last passed."
while read -r run sha; do
  [[ "$run $sha" =~ ^[0-9]+\ [0-9a-f]{40}$ ]] || continue
  # A night with nothing to do is green too, but its jobs were skipped.
  jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" \
    --jq '"\(.total_count) \([.jobs[] | select(.conclusion == "success")] | length)"')" || say true "GitHub does not say what run $run did."
  [ "${jobs% *}" = "${jobs#* }" ] || continue
  files="$(git -c core.quotePath=false diff --name-only --no-renames "$sha" HEAD 2>/dev/null)" || say true "The commit of run $run is not in this history."
  changed="$(grep -E "$OWN" <<<"$files" || true)"
  [ -z "$changed" ] || say true "Changed since run $run passed:"$'\n'"$changed"
  say false "Nothing of this part changed since run $run passed."
done <<<"$runs"
say true "It never passed with every job."
