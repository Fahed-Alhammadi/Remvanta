#!/usr/bin/env bash
# Decides which jobs of .github/workflows/ci.yml a run needs, so that every change is tested once
# and starts only the jobs it can break. When unsure, everything runs.
#
#   scripts/ci-plan.sh             in ci.yml: reads the GITHUB_* variables and BEFORE (what main
#                                  was before the push), writes to GITHUB_OUTPUT
#   scripts/ci-plan.sh --classify  reads changed paths from stdin, prints what they need
#   scripts/ci-plan.sh --release   in release.yml: passes only when CI passed for this commit and
#                                  one run with exactly these files skipped no job
#
# - By hand: everything. Weekly: only the audit.
# - Pull request, push to main: what changed since the newest commit of main whose run passed, so a
#   run that failed or was cancelled is made up for by the next one.
# - Push to main with exactly the files a pull request run has passed with: nothing again.
# Tested by scripts/ci-plan-test.sh. Needs bash, git with the whole history, and gh.
set -euo pipefail

PARTS="server console image proof core core_linux desktop desktop_linux tunnel audit"
for part in $PARTS; do declare "$part=false"; done
need() { for part in "$@"; do declare -g "$part=true"; done; }
# shellcheck disable=SC2086 # one word for each part
everything() { need $PARTS; }

# classify: adds up what the paths on stdin need. The order matters: first match wins.
classify() {
  local path
  while IFS= read -r path; do
    case "$path" in
      "") ;;
      # The apps carry the changelog. (A "*" also matches "/", so only names without one are texts.)
      CHANGELOG.md) everything ;;
      # scripts/e2e-tunnel.sh sets its reverse proxies up as this guide says.
      docs/guides/https.md) need tunnel ;;
      docs/* | Website/* | screenshots/* | .github/ISSUE_TEMPLATE/* | .github/*.md | .github/dependabot.yml) ;;
      # What decides about versions and packages: everything, and with it the audit.
      */Cargo.lock | */Cargo.toml | */package.json | */pnpm-lock.yaml | server/go.mod | server/go.sum)
        case "$path" in core/proof/*) need proof audit ;; *) everything ;; esac ;;
      # Only tests: they run, and nothing is built from them.
      server/*_test.go) need server ;;
      core/crates/*/tests/*) need core ;;
      apps/console/src/*.test.ts | apps/console/src/*.test.tsx) need console ;;
      apps/desktop/src/*.test.ts | apps/desktop/src/*.test.tsx) need desktop_linux ;;
      apps/console/e2e/tunnel.* | apps/console/e2e/moves.spec.ts | apps/console/e2e/reload.spec.ts | apps/console/e2e/through.ts) need console tunnel ;;
      # Making a release: no job here uses it. scripts/release-test.sh runs with every change (job "changes").
      scripts/release.sh | scripts/release-*.sh | scripts/release-*.ps1 | scripts/lib/page.swift | .github/workflows/release-check.yml | .github/workflows/publish.yml) ;;
      # Run by hand only: the pictures of README and website, and the test on a real Windows PC.
      scripts/readme-pictures.mjs | scripts/e2e-windows-service.sh | scripts/lib/windows-in-browser.mjs | apps/desktop/windows/service-test.ps1) ;;
      # The end-to-end tests on Linux run against the server's image.
      server/*) need server image core_linux desktop_linux tunnel ;;
      # The console is in the image, a browser controls the core with it, and the app uses its styles.
      apps/console/*) need console image core_linux desktop desktop_linux tunnel ;;
      core/proof/*) need proof ;;
      core/crates/* | core/agent/*) need core core_linux desktop desktop_linux tunnel ;;
      apps/desktop/*) need desktop desktop_linux ;;
      */*) everything ;; # contracts, docker, scripts, workflows and every folder nobody thought of
      *.md) ;;
      *) everything ;;
    esac
  done
}

print() { for part in $PARTS; do echo "$part=${!part}"; done; }

runs() { gh api "repos/$GITHUB_REPOSITORY/actions/workflows/ci.yml/runs?$1" --jq "$2"; }

# pull_request_run: prints "RUN COMMIT" of a pull request run that passed for a commit with exactly
# the files that are checked out. Only a number and a commit are an answer: on an error gh prints
# what GitHub said.
pull_request_run() {
  local tree answer
  tree="$(git rev-parse 'HEAD^{tree}')" || return 1
  answer="$(runs "event=pull_request&status=success&per_page=30" \
    "[.workflow_runs[] | select(.head_commit.tree_id == \"$tree\") | \"\(.id) \(.head_sha)\"] | first // empty")" || return 1
  [[ "$answer" =~ ^[0-9]+\ [0-9a-f]{40}$ ]] || return 1
  echo "$answer"
}

# same_files: that run tested the pull request merged into main. Those are these files only when
# the pull request already held all of main.
same_files() {
  local answer id head
  answer="$(pull_request_run)" || return 1
  read -r id head <<<"$answer"
  [[ "${BEFORE:-}" =~ ^[0-9a-f]{40}$ ]] || return 1
  case "$(gh api "repos/$GITHUB_REPOSITORY/compare/$BEFORE...$head" --jq .status || true)" in
    ahead | identical) echo "Run $id of the pull request passed with the same files." ;;
    *) return 1 ;;
  esac
}

# passed_commit: the newest commit in this history whose run on main passed.
passed_commit() {
  local answer sha
  answer="$(runs "branch=main&status=success&per_page=100" \
    '.workflow_runs[] | select(.event == "push" or .event == "workflow_dispatch") | .head_sha')" || return 1
  while read -r sha; do
    [[ "$sha" =~ ^[0-9a-f]{40}$ ]] || continue
    git merge-base --is-ancestor "$sha" HEAD 2>/dev/null || continue
    echo "$sha"
    return 0
  done <<<"$answer"
  return 1
}

plan() {
  local base files
  case "$GITHUB_EVENT_NAME" in
    schedule)
      echo "The weekly run: only the audit."
      need audit
      return
      ;;
    push) if same_files; then return; fi ;;
    pull_request) ;;
    *)
      echo "Started by hand: everything."
      everything
      return
      ;;
  esac
  if ! base="$(passed_commit)" || ! files="$(git -c core.quotePath=false diff --name-only --no-renames "$base" HEAD)"; then
    echo "No passed commit to compare with: everything."
    everything
    return
  fi
  echo "Changed since $base, the last commit that passed:"
  printf '%s\n' "${files:-(nothing)}"
  classify <<<"$files"
}

# release: a green run may have skipped jobs, and a skipped job is no proof. So one run with
# exactly these files must have passed with every job.
release() {
  local answer id full="" candidates
  if ! answer="$(runs "head_sha=$GITHUB_SHA&status=success" \
    '.workflow_runs[] | select(.event == "push" or .event == "workflow_dispatch") | .id')" || ! [[ "$answer" =~ ^[0-9] ]]; then
    echo "::error::CI has not passed for $GITHUB_SHA. Wait for the run on main, then run this again."
    return 1
  fi
  candidates="$answer"$'\n'"$(pull_request_run | cut -d' ' -f1 || true)"
  while read -r id; do
    [[ "$id" =~ ^[0-9]+$ ]] || continue
    if [ "$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$id/jobs?per_page=100" \
      --jq '[.jobs[] | select(.conclusion != "success")] | length')" = 0 ]; then full="$id"; fi
  done <<<"$candidates"
  if [ -z "$full" ]; then
    echo "::error::No run with these files in which every job ran. Start one (gh workflow run ci.yml --ref main), wait for green, then run this again."
    return 1
  fi
  echo "CI passed, and run $full with these files skipped nothing."
}

case "${1:-}" in
  --classify) classify && print ;;
  --release) release ;;
  "") plan && print | tee -a "$GITHUB_OUTPUT" ;;
  *) echo "usage: scripts/ci-plan.sh [--classify | --release]" >&2 && exit 64 ;;
esac
