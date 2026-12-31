#!/usr/bin/env bash
# Which parts the night test has to run: the server, the apps, or none. A part runs when something of it changed since the last commit
# for which everything of it passed (scripts/proof.sh). Started by hand it runs what was asked for.
#
#   PART=<all|server|apps, by hand> scripts/nightly.sh      writes server= and apps= (true or false) to GITHUB_OUTPUT
#
# Which files belong to a part: scripts/parts.sh. Used by .github/workflows/nightly.yml. When in doubt it says true. Tested by
# scripts/ci-test.sh. Needs bash, git with the whole history, and gh.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
say() { # PART true|false WHY
  echo "$1: $3"
  echo "$1=$2" >>"$GITHUB_OUTPUT"
}
if [ "$GITHUB_EVENT_NAME" != schedule ]; then
  case "${PART:-}" in all | server | apps) ;; *) echo "there is no part '${PART:-}'" >&2 && exit 64 ;; esac
  for part in server apps; do
    case "$PART" in all | "$part") say "$part" true "asked for by hand." ;; *) say "$part" false "not asked for." ;; esac
  done
  exit
fi

# Newest first, each commit once.
commits="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/nightly.yml/runs?branch=main&per_page=100" --jq '.workflow_runs[].head_sha')" || commits="no answer"
look() { # PART
  local commit files changed state
  [ "$commits" != "no answer" ] || { say "$1" true "GitHub does not say when it last passed." && return; }
  while read -r commit; do
    [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || continue
    state=0
    "$HERE/proof.sh" "$1" "$commit" >/dev/null || state=$?
    case "$state" in 0) ;; 1) continue ;; *) say "$1" true "GitHub does not say what passed for $commit." && return ;; esac
    files="$(git -c core.quotePath=false diff --name-only --no-renames "$commit" HEAD 2>/dev/null)" || { say "$1" true "$commit is not in this history." && return; }
    changed="$("$HERE/parts.sh" "full_$1" <<<"$files")" || { say "$1" true "not every file can be sorted." && return; }
    if [ -n "$changed" ]; then say "$1" true "changed since it passed for $commit:"$'\n'"$changed"; else say "$1" false "nothing changed since it passed for $commit."; fi
    return
  done <<<"$(awk '!seen[$0]++' <<<"$commits")"
  say "$1" true "it never passed with every job."
}
look server
look apps
