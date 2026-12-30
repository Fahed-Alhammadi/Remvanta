#!/usr/bin/env bash
# Which files belong to which part of the project. The only place that says it: a pull request and the night ask here.
#
#   scripts/parts.sh PART <files     prints those of PART
#   scripts/parts.sh all <files      writes PART=true or PART=false to GITHUB_OUTPUT for each part of a pull request
#
# Used by .github/workflows/pull-request.yml and by scripts/nightly.sh. Tested by scripts/ci-test.sh. Needs bash.
set -euo pipefail

# The parts of a pull request. Each is a job of that name in pull-request.yml, and an output of its first job.
CHANGE="server app_linux app_windows app_mac audit_server audit_apps texts scripts"

SERVER='server/|apps/console/|contracts/|docker/|Dockerfile$|\.dockerignore$|docker-compose\.yaml$|\.env\.example$'
# The app is built with these files of the web page: app/src/app.css and windows/allow.tsx take them in.
SHARED='apps/console/src/(app\.css|tokens\.css|icons\.tsx|chevron\.svg|tick\.svg)$'
WINDOWS='core/crates/engine/src/windows\.rs$|apps/desktop/build\.ps1$|apps/desktop/windows/(remvanta\.nsi|start-check\.ps1)$|apps/desktop/src-tauri/src/(windows|service/win)\.rs$'
MAC='core/crates/engine/src/macos\.rs$|apps/desktop/build-mac\.sh$|apps/desktop/src-tauri/macos/|apps/desktop/src-tauri/src/mac\.rs$'
# Scripts that no test of the server or the apps runs: texts, pictures, releases, and what starts the tests.
OTHER='scripts/(check-links\.py|readme-pictures\.mjs|openh264-repair\.sh|(parts|ready|nightly|sessions|ci-test)\.sh|release[^/]*)$'

part() {
  local no='$^' # nothing
  case "$1" in
    server) yes="$SERVER|scripts/(smoke|e2e-console|lib/go)\.sh$" ;;
    app_linux) yes="core/|apps/desktop/|contracts/|$SHARED|scripts/test-core-in-docker\.sh$" no="core/proof/|apps/desktop/windows/service-test\.ps1$|$WINDOWS|$MAC" ;;
    app_windows) yes="$WINDOWS|scripts/ci-nasm\.ps1$" ;;
    app_mac) yes="$MAC" ;;
    audit_server) yes='server/go\.sum$|apps/console/pnpm-lock\.yaml$' ;;
    audit_apps) yes='(core|apps/desktop/src-tauri)/Cargo\.lock$|apps/desktop/pnpm-lock\.yaml$' ;;
    texts) yes='.*\.md$|Website/|docs/|scripts/|contracts/|screenshots/|LICENSE$|docker-compose\.yaml$|\.env\.example$' ;;
    scripts) yes='.*\.sh$|\.github/workflows/' ;;
    # The full tests at night. A script nobody has sorted counts for both.
    full_server) yes="$SERVER|scripts/|\.github/workflows/(server|audit-server|sessions|full-server)\.yml$" no="$OTHER" ;;
    full_apps) yes="core/|apps/desktop/|contracts/|LICENSE$|CHANGELOG\.md$|$SHARED|scripts/|\.github/workflows/(app-[a-z]+|audit-apps|sessions|full-apps)\.yml$" no="$OTHER" ;;
    *) echo "there is no part '$1'" >&2 && exit 64 ;;
  esac
  { grep -E "^($yes)" || true; } | { grep -vE "^($no)" || true; }
}

files="$(cat)"
# Git puts a name with a quote, a backslash or a tab in quotes. It would match nothing here, and nothing would be tested.
if grep -q '^"' <<<"$files"; then echo "a file name with special characters: $(grep -m1 '^"' <<<"$files")" >&2; exit 1; fi
if [ "${1:?usage: scripts/parts.sh PART|all}" != all ]; then part "$1" <<<"$files"; exit; fi
[ -n "$files" ] || { echo "a change without files: something is wrong" >&2; exit 1; }
for one in $CHANGE; do
  mine="$(part "$one" <<<"$files")"
  if [ -n "$mine" ]; then echo "$one=true" && echo "$one: $(head -3 <<<"$mine" | paste -sd' ' -)" >&2; else echo "$one=false"; fi
done >>"$GITHUB_OUTPUT"
