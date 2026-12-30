#!/usr/bin/env bash
# The one check that has to pass before a merge. Each part has workflows of its own that start only for their files, and
# GitHub cannot ask for a check that may not start. So this one always starts, waits for the others of the same commit
# and passes when all of them did.
#
#   SHA=<head of the pull request> scripts/ready.sh
#
# Used by .github/workflows/ready.yml. Tested by scripts/ci-test.sh. Needs bash and gh.
set -euo pipefail

: "${SHA:?}" "${GITHUB_REPOSITORY:?}"
PAUSE="${REMVANTA_READY_PAUSE:-15}"
MOST="${REMVANTA_READY_TRIES:-380}" # looks, about 95 minutes
quiet=0
for ((look = 1; look <= MOST; look++)); do
  # GitHub makes all runs of a commit at the same moment, but not in the same second. So the first look waits, and the end has to be seen twice.
  sleep "$PAUSE"
  if ! runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs?head_sha=$SHA&event=pull_request&per_page=100" --jq '
    [.workflow_runs[] | select(.path != ".github/workflows/ready.yml")] | group_by(.workflow_id) | map(max_by(.id))[]
    | "\(.status) \(.conclusion) \(.name)"')"; then
    echo "GitHub gives no answer, look $look." && quiet=0 && continue
  fi
  failed="$(grep '^completed ' <<<"$runs" | grep -vE '^completed (success|skipped|neutral) ' || true)"
  if [ -n "$failed" ]; then
    echo "::error::Not ready to merge:" && echo "$failed" && exit 1
  fi
  waiting="$(grep -v '^completed ' <<<"$runs" | grep . || true)"
  if [ -n "$waiting" ]; then
    quiet=0
    [ $((look % 8)) -ne 1 ] || echo "Waiting for: $(cut -d' ' -f3- <<<"$waiting" | paste -sd, -)"
    continue
  fi
  quiet=$((quiet + 1))
  if [ "$quiet" -ge 2 ]; then
    echo "Ready to merge. Passed:" && echo "${runs:-(no other check starts for these files)}" && exit 0
  fi
done
echo "::error::The other checks took too long." && exit 1
