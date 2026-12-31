#!/usr/bin/env bash
# Whether everything of a part passed for exactly this commit in the night test (.github/workflows/nightly.yml), by night or by hand:
# its own jobs, its audit, and the sessions, which belong to both parts. What the other part did does not count.
#
#   scripts/proof.sh server|apps <commit>      ends with 0 when it did, with 1 when that is not known, with 2 when GitHub gives no answer
#
# Used by scripts/release.sh (no release without it) and scripts/nightly.sh. Reads GITHUB_REPOSITORY. Tested by scripts/ci-test.sh.
# Needs bash and gh.
set -euo pipefail

# The jobs of nightly.yml that call a workflow. Their jobs are named "server / ...". One that was left out is a single job
# named "server", which proves nothing.
case "${1:-}" in
  server) left="server sessions audit_server" ;;
  apps) left="app sessions audit_apps" ;;
  *) echo "usage: scripts/proof.sh server|apps <commit>" >&2 && exit 64 ;;
esac
# How the jobs begin that each must have. While a run goes on, GitHub names only those that could start.
names() {
  case "$1" in
    server) printf '%s\n' "Server" "Web console" "Image" ;;
    app) printf '%s\n' "Linux: core" "Linux: app" "Windows: core" "Windows: app" "Mac: core" "Mac: app" ;;
    sessions) echo "A browser" ;;
    audit_*) echo "Dependency audit" ;;
  esac
}
[[ "${2:-}" =~ ^[0-9a-f]{40}$ ]] || { echo "this is no commit: ${2:-}" >&2; exit 64; }

runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/nightly.yml/runs?head_sha=$2&per_page=100" --jq '.workflow_runs[].id')" || exit 2
while read -r run; do
  [[ "$run" =~ ^[0-9]+$ ]] || continue
  jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" \
    --jq 'if .total_count == (.jobs | length) then .jobs[] | "\(.conclusion) \(.name)" else empty end')" || exit 2
  open=
  for one in $left; do
    mine="$(grep -E "^[a-z_]+ $one / " <<<"$jobs" || true)"
    # Every job of it passed, and none that must be there is missing: a skipped test is no test.
    passed=yes
    if grep -qv '^success ' <<<"$mine"; then passed=; fi
    while read -r name; do grep -qF "success $one / $name" <<<"$mine" || passed=; done <<<"$(names "$one")"
    if [ -n "$passed" ]; then echo "$one passed in run $run."; else open="$open $one"; fi
  done
  left="$open"
  [ -n "$left" ] || exit 0
done <<<"$runs"
echo "Not known to have passed:$left"
exit 1
