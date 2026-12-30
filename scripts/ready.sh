#!/usr/bin/env bash
# The last job of a pull request, and the one check a merge waits for: every part the change belongs to was tested and
# passed, and nothing else was left out. It starts when all others have ended, so it waits for nothing itself.
#
#   NEEDS=<the jobs before it, as GitHub gives them> scripts/ready.sh
#
# Used by .github/workflows/pull-request.yml. Tested by scripts/ci-test.sh. Needs bash and jq.
set -euo pipefail

: "${NEEDS:?}"
# "which" says for each part whether it had to run. A part it does not name, or a job that is missing, is a mistake in the workflow.
wrong="$(jq -r '
  .which as $which
  | (if $which.result != "success" then "which: \($which.result)" else empty end),
    ((to_entries | map(select(.key != "which"))) as $jobs
    | (($which.outputs // {} | keys) + ($jobs | map(.key)) | unique[]) as $part
    | ($which.outputs[$part]? // "not said") as $asked
    | (.[$part].result // "no job") as $result
    | select(($asked == "true" and $result == "success") or ($asked == "false" and $result == "skipped") | not)
    | "\($part): \($result), had to run: \($asked)")' <<<"$NEEDS")"
if [ -n "$wrong" ]; then echo "::error::Not ready to merge:" && echo "$wrong" && exit 1; fi
[ "$(jq 'length' <<<"$NEEDS")" -gt 1 ] || { echo "::error::There are no other jobs." && exit 1; }
echo "Ready to merge. Passed: $(jq -r '[to_entries[] | select(.value.result == "success" and .key != "which") | .key] | join(", ")' <<<"$NEEDS")"
