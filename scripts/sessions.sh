#!/usr/bin/env bash
# Whether the session tests passed for exactly this commit, in the full test of the server or of the apps. They need both,
# so they are in both full tests, and once for a commit is enough.
#
#   scripts/sessions.sh <commit>      ends with 0 when they did. Anything else, also no answer, means: not known to have passed.
#
# Used by scripts/nightly.sh (then they are left out) and scripts/release.sh (which wants this proof when they were).
# Reads GITHUB_REPOSITORY. Tested by scripts/ci-test.sh. Needs bash and gh.
set -euo pipefail

[[ "${1:-}" =~ ^[0-9a-f]{40}$ ]] || { echo "this is no commit: ${1:-}" >&2; exit 64; }
for part in server apps; do
  runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/full-$part.yml/runs?head_sha=$1&per_page=100" --jq '.workflow_runs[].id')" || continue
  while read -r run; do
    [[ "$run" =~ ^[0-9]+$ ]] || continue
    # A job of sessions.yml is named "sessions / ...". Left out it is one job named "sessions", which proves nothing.
    jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" \
      --jq '[.jobs[] | select(.name | startswith("sessions / ")) | .conclusion] | "\(length) \(map(select(. == "success")) | length)"')" || continue
    if [[ "$jobs" =~ ^[1-9][0-9]*\ [0-9]+$ ]] && [ "${jobs% *}" = "${jobs#* }" ]; then
      echo "The session tests passed for this commit in run $run."
      exit 0
    fi
  done <<<"$runs"
done
exit 1
