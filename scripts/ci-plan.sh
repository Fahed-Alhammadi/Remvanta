#!/usr/bin/env bash
# Decides which jobs of .github/workflows/ci.yml a run needs. A change starts the quick tests of the parts it
# touches, and the jobs of the Mac or of Windows only when it touches code of that system. The long tests (e2e,
# and both systems) run once, before a release, in a run started by hand. When unsure, all quick tests run.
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

PARTS="server console image core desktop mac windows e2e audit"
for part in $PARTS; do declare "$part=false"; done
need() { for part in "$@"; do declare -g "$part=true"; done; }
# shellcheck disable=SC2086 # one word for each part
everything() { need $PARTS; }
quick() { need server console image core desktop; }

# classify: adds up what the paths on stdin need. The order matters: first match wins.
classify() {
  local path
  while IFS= read -r path; do
    case "$path" in
      "") ;;
      docs/* | Website/* | screenshots/* | LICENSE | .github/ISSUE_TEMPLATE/* | .github/*.md | .github/dependabot.yml) ;;
      # The first job tests how a release is made (scripts/release-test.sh) and checks every shell script, always.
      # The end-to-end tests themselves run before a release. The trial program is not shipped.
      .github/workflows/release.yml | .github/workflows/release-check.yml | .github/workflows/publish.yml | .github/workflows/pages.yml) ;;
      scripts/smoke.sh | scripts/e2e-console.sh) need image ;;
      scripts/test-core-in-docker.sh | scripts/lib/test-sound.sh) need core ;;
      scripts/ci-nasm.ps1) need windows ;;
      scripts/ci-plan*.sh | scripts/release* | scripts/e2e-* | scripts/lib/* | scripts/test-* | scripts/readme-pictures.mjs | scripts/check-links.py | \
        apps/desktop/windows/service-test.ps1 | apps/desktop/windows/shot.mjs | core/proof/*) ;;
      # Versions of libraries: their part, and the audit.
      core/*Cargo.lock | core/*Cargo.toml) need core desktop audit ;;
      apps/desktop/*Cargo.lock | apps/desktop/*Cargo.toml | apps/desktop/package.json | apps/desktop/pnpm-lock.yaml) need desktop audit ;;
      apps/console/package.json | apps/console/pnpm-lock.yaml) need console image desktop audit ;;
      server/go.mod | server/go.sum) need server image audit ;;
      # Only tests: nothing is built from them.
      server/*_test.go) need server ;;
      core/crates/*/tests/*) need core ;;
      apps/console/src/*.test.ts | apps/console/src/*.test.tsx) need console ;;
      server/*) need server image ;;
      # The console is in the image, and the app uses its styles and some of its files.
      apps/console/*) need console image desktop ;;
      Dockerfile | .dockerignore | docker-compose.yaml | .env.example | docker/*) need image ;;
      # Code of one system also runs there.
      core/crates/engine/src/macos.rs) need core mac ;;
      core/crates/engine/src/windows.rs) need core windows ;;
      core/*) need core desktop ;;
      apps/desktop/build-mac.sh | apps/desktop/src-tauri/macos/* | apps/desktop/src-tauri/src/mac.rs) need desktop mac ;;
      apps/desktop/build.ps1 | apps/desktop/windows/* | apps/desktop/src-tauri/src/windows.rs | apps/desktop/src-tauri/src/service/win.rs) need desktop windows ;;
      apps/desktop/*) need desktop ;;
      contracts/*) need server console core desktop ;;
      */*) quick ;; # workflows, and every folder nobody thought of
      *.md) ;;
      *) quick ;;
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
    echo "No passed commit to compare with: all quick tests."
    quick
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
