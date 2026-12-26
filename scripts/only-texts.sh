#!/bin/sh
# Says whether a change needs the builds and tests: reads the changed paths, one a line, and
# prints "code=true" or "code=false". Only texts, the website and pictures need none.
#
#   git diff --name-only <before> <after> | sh scripts/only-texts.sh
#   sh scripts/only-texts.sh --test
#
# A path it does not know is code, and so is an empty list. The changelog and the license are
# code: the apps carry them.
set -eu
judge() {
    seen=
    while IFS= read -r path; do
        [ -n "$path" ] || continue
        seen=1
        case "$path" in
            CHANGELOG.md) echo "code=true"; return ;;
            docs/* | Website/* | screenshots/* | .github/ISSUE_TEMPLATE/* | .github/*.md) ;;
            */*) echo "code=true"; return ;;
            *.md) ;;
            *) echo "code=true"; return ;;
        esac
    done
    if [ -n "$seen" ]; then echo "code=false"; else echo "code=true"; fi
}
[ "${1:-}" = "--test" ] || { judge; exit; }

expect() { # answer, paths
    answer=$1
    shift
    got=$(printf '%s\n' "$@" | judge)
    [ "$got" = "code=$answer" ] || { echo "FAIL: $* is said to be $got" >&2; exit 1; }
}
expect false README.md
expect false docs/guides/install.md Website/index.html screenshots/web/01-sign-in.png .github/ISSUE_TEMPLATE/bug_report.yml
expect true README.md core/Cargo.toml
expect true ""
for one in CHANGELOG.md LICENSE Dockerfile contracts/control.md .github/workflows/ci.yml scripts/smoke.sh apps/desktop/README.md something-new; do
    expect true "$one"
done
echo "ok: texts and code are told apart"
