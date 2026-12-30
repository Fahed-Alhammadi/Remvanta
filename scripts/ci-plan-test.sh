#!/usr/bin/env bash
# Tests scripts/ci-plan.sh, which decides what CI runs and whether a release may be built: a mistake
# there would skip tests and nobody would see it. Needs bash and git; GitHub's answers are faked.
set -euo pipefail

PLAN="$(cd "$(dirname "$0")" && pwd)/ci-plan.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
failed=0
ALL="server console image core desktop mac windows e2e audit"
QUICK="server console image core desktop"

expect() { # NAME WANT GOT
  if [ "$2" = "$3" ]; then echo "ok    $1"; else
    echo "FAIL  $1: want '$2', got '$3'" >&2
    failed=1
  fi
}
needed() { sed -n 's/=true$//p' | tr '\n' ' ' | sed 's/ $//'; }

# --- which jobs a path needs
paths() { # WANT PATH...
  local want="$1"
  shift
  expect "$*" "$want" "$(printf '%s\n' "$@" | bash "$PLAN" --classify | needed)"
}
paths "" README.md SECURITY.md docs/guides/install.md docs/a.sh Website/index.html screenshots/web/01-sign-in.png \
  .github/ISSUE_TEMPLATE/bug_report.yml .github/PULL_REQUEST_TEMPLATE.md .github/dependabot.yml CHANGELOG.md LICENSE docs/guides/https.md
# Making a release and running the long tests: the first job checks these scripts, always.
paths "" scripts/release.sh scripts/release-test.sh scripts/release-windows.ps1 .github/workflows/release.yml .github/workflows/release-check.yml \
  .github/workflows/publish.yml scripts/ci-plan.sh scripts/e2e-tunnel.sh scripts/e2e-windows-service.sh scripts/lib/line.py \
  scripts/readme-pictures.mjs apps/desktop/windows/service-test.ps1 core/proof/src/main.rs core/proof/Cargo.lock
paths "server" server/internal/api/api_test.go README.md
paths "core" core/crates/protocol/tests/vectors.rs scripts/test-core-in-docker.sh
paths "console" apps/console/src/viewer/input.test.ts
paths "server image" server/internal/api/api.go server/cmd/remvanta/main.go
paths "console image desktop" apps/console/src/app.css apps/console/index.html
paths "image" Dockerfile .dockerignore docker-compose.yaml .env.example docker/run.sh scripts/smoke.sh
paths "core desktop" core/crates/engine/src/files.rs core/crates/engine/src/testfolder.rs core/build.sh core/.cargo/config.toml
paths "desktop" apps/desktop/src-tauri/src/main.rs apps/desktop/src/windows/panel.tsx apps/desktop/linux/tools.sh
# Code of one system runs there too.
paths "core mac" core/crates/engine/src/macos.rs
paths "core windows" core/crates/engine/src/windows.rs
paths "desktop mac" apps/desktop/src-tauri/macos/Native.swift apps/desktop/src-tauri/src/mac.rs apps/desktop/build-mac.sh
paths "desktop windows" apps/desktop/src-tauri/src/service/win.rs apps/desktop/src-tauri/src/windows.rs apps/desktop/windows/remvanta.nsi apps/desktop/build.ps1
paths "windows" scripts/ci-nasm.ps1
paths "core desktop audit" core/Cargo.lock core/crates/engine/Cargo.toml
paths "desktop audit" apps/desktop/src-tauri/Cargo.lock apps/desktop/pnpm-lock.yaml
paths "console image desktop audit" apps/console/package.json
paths "server image audit" server/go.sum
paths "server console core desktop" contracts/openapi.yaml contracts/vectors/join-messages.json
for path in .github/workflows/ci.yml .gitattributes something-new new-folder/README.md 'odd "name".rs'; do
  paths "$QUICK" README.md "$path"
done

# --- what a run is compared with, and what a release needs
mkdir "$WORK/bin" "$WORK/repo"
# The fake gh: the FAKE_* variables are the filtered answers, "error" is a failed call.
cat >"$WORK/bin/gh" <<'FAKE'
#!/usr/bin/env bash
case "$2" in
  *"/ci.yml/runs?event=pull_request&status=success"*)
    # The question must be about the files that are checked out.
    [[ "$4" == *"$(git rev-parse 'HEAD^{tree}')"* ]] || exit 2
    answer="$FAKE_PR" ;;
  *"/ci.yml/runs?branch=main&status=success"*) answer="$FAKE_RUNS" ;;
  *"/ci.yml/runs?head_sha=$GITHUB_SHA&status=success") answer="$FAKE_HERE" ;;
  "repos/o/r/compare/$BEFORE...$PR_HEAD") answer="$FAKE_COMPARE" ;;
  */actions/runs/11/jobs*) answer="$FAKE_SKIPPED_11" ;;
  */actions/runs/4711/jobs*) answer="$FAKE_SKIPPED_4711" ;;
  *) echo "unexpected: $*" >&2; exit 2 ;;
esac
if [ "$answer" = error ]; then echo '{"message":"Server Error"}'; exit 1; fi
printf '%s\n' "$answer"
FAKE
chmod +x "$WORK/bin/gh"
cd "$WORK/repo"
g() { git -c user.name=test -c user.email=test@example.com -c commit.gpgsign=false "$@"; }
g init -q -b main .
commit() { # FILE
  mkdir -p "$(dirname "$1")"
  echo "$RANDOM $RANDOM" >>"$1"
  g add -A
  g commit -qm "$1"
  g rev-parse HEAD
}
export PATH="$WORK/bin:$PATH" GITHUB_REPOSITORY=o/r GITHUB_OUTPUT="$WORK/out" GITHUB_SHA=3333333333333333333333333333333333333333
export FAKE_PR="" FAKE_RUNS="" FAKE_COMPARE=ahead FAKE_HERE="" FAKE_SKIPPED_11=0 FAKE_SKIPPED_4711=0
export BEFORE=1111111111111111111111111111111111111111 PR_HEAD=2222222222222222222222222222222222222222
run() { # NAME WANT EVENT
  : >"$GITHUB_OUTPUT"
  if GITHUB_EVENT_NAME="$3" bash "$PLAN" >"$WORK/log" 2>&1; then
    expect "$1" "$2" "$(needed <"$GITHUB_OUTPUT")"
  else
    cat "$WORK/log" >&2
    expect "$1" "$2" "the script failed"
  fi
}
SERVER="server image"
A="$(commit server/a.go)"
B="$(commit server/a.go)"
commit README.md >/dev/null
OTHER=0123456789012345678901234567890123456789

FAKE_RUNS="$B"
run "a text after a passed commit" "" push
run "started by hand" "$ALL" workflow_dispatch
run "the weekly run" "audit" schedule
FAKE_RUNS="$A"
run "a text after a failed change makes up for it" "$SERVER" push
run "a pull request makes up for it too" "$SERVER" pull_request
FAKE_RUNS="$OTHER"$'\n'"$A"
run "a commit that is not in this history is passed over" "$SERVER" push
FAKE_RUNS="$OTHER"
run "no passed run in this history" "$QUICK" push
FAKE_RUNS=""
run "no passed run" "$QUICK" push
FAKE_RUNS=error
run "GitHub gives no answer" "$QUICK" push

FAKE_RUNS="$A" FAKE_PR="4711 $PR_HEAD"
run "a pull request passed with the same files" "" push
run "that never counts for a pull request itself" "$SERVER" pull_request
run "nor for a run by hand" "$ALL" workflow_dispatch
for FAKE_COMPARE in diverged behind error ""; do
  run "not when the pull request was not up to date with main ($FAKE_COMPARE)" "$SERVER" push
done
FAKE_COMPARE=identical
run "a pull request merged as it is" "" push
before="$BEFORE" BEFORE=""
run "not without knowing what main was before" "$SERVER" push
BEFORE="$before" FAKE_PR=error
run "an error is no yes" "$SERVER" push
FAKE_PR='{"message":"Not Found"}'
run "an error text is no yes" "$SERVER" push

release() { # NAME WANT
  local got=refused
  if bash "$PLAN" --release >"$WORK/log" 2>&1; then got=released; fi
  expect "release: $1" "$2" "$got"
}
FAKE_PR=""
release "no passed run of this commit" refused
FAKE_HERE=error
release "GitHub gives no answer" refused
FAKE_HERE=11
release "every job ran" released
FAKE_SKIPPED_11=3
release "jobs were skipped" refused
FAKE_SKIPPED_11=error
release "the jobs are not known" refused
FAKE_SKIPPED_11=3 FAKE_PR="4711 $PR_HEAD"
release "jobs were skipped, but the pull request ran them all with the same files" released
FAKE_SKIPPED_4711=2
release "the pull request skipped some too" refused
FAKE_SKIPPED_4711=0 FAKE_HERE=""
release "only the pull request passed" refused

[ "$failed" = 0 ] || { echo "ci-plan test failed" >&2; exit 1; }
echo "ci-plan test passed"
