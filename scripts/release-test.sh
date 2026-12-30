#!/usr/bin/env bash
# Tests scripts/release.sh, which decides whether a release may be published: a mistake there would publish files
# nobody checked, or change what users get although something was refused. Needs bash and jq; GitHub, the registry and
# the downloads are faked with files.
set -euo pipefail

RELEASE="$(cd "$(dirname "$0")" && pwd)/release.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
failed=0
# Also for what release.sh makes with mktemp: it runs once on a computer of GitHub and leaves that behind.
export TMPDIR="$WORK/tmp"
mkdir "$TMPDIR"
export WORK TAG=v1.10.0 GITHUB_REPOSITORY=Owner/App REMVANTA_RELEASE_PAUSE=0 PATH="$WORK/bin:$PATH"
IMAGE=ghcr.io/owner/app
A="sha256:$(printf 'a%.0s' {1..64})"
B="sha256:$(printf 'b%.0s' {1..64})"
COMMIT="$(printf 'c%.0s' {1..40})"
export COMMIT
NAMES="Remvanta-1.10.0-macos-arm64.app.tar.gz Remvanta-1.10.0-macos-arm64.zip Remvanta-1.10.0-x64-Setup.exe Remvanta-1.10.0-x86_64.AppImage latest.json"

# --- the fakes. What GitHub holds is in $WORK/github, what the registry holds in $WORK/registry (a file for each
# name with its digest). Each change is a line in $WORK/changes.
mkdir "$WORK/bin"
cat >"$WORK/bin/gh" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
hub="$WORK/github" TAG_V="${TAG#server-}"
all=("$@")
after() { local i; for ((i = 0; i < ${#all[@]}; i++)); do if [ "${all[i]}" = "$1" ]; then echo "${all[i + 1]}"; fi; done; }
case "$1 $2" in
  "api -X")
    echo "delete ${4##*/}" >>"$WORK/changes"
    jq --argjson id "${4##*/}" 'map(select(.id != $id))' "$hub/releases" >"$hub/new" && mv "$hub/new" "$hub/releases" ;;
  "api "*)
    [ ! -e "$hub/error" ] || { echo '{"message":"Server Error"}'; exit 1; }
    for path in "$2" "$3"; do case "$path" in repos/*) break ;; esac; done
    case "$path" in
      "repos/Owner/App/releases?per_page=100") file=releases ;;
      repos/Owner/App/releases/*) jq --argjson id "${path##*/}" '.[] | select(.id == $id)' "$hub/releases" >"$hub/one"; file=one ;;
      "repos/Owner/App/git/ref/tags/$TAG") file=ref ;;
      repos/Owner/App/git/tags/*) file=tag ;;
      "repos/Owner/App/actions/workflows/release-apps.yml/runs?event=push&branch=$TAG&per_page=100") file=runs ;;
      "repos/Owner/App/actions/workflows/release-server.yml/runs?event=push&branch=server-$TAG_V&per_page=100") file=runs ;;
      "repos/Owner/App/actions/workflows/full-server.yml/runs?head_sha=$COMMIT&status=success&per_page=100") file=fullserver ;;
      "repos/Owner/App/actions/workflows/full-apps.yml/runs?head_sha=$COMMIT&status=success&per_page=100") file=full ;;
      "repos/Owner/App/actions/workflows/full-server.yml/runs?head_sha=$COMMIT&per_page=100") file=othersserver ;;
      "repos/Owner/App/actions/workflows/full-apps.yml/runs?head_sha=$COMMIT&per_page=100") file=othersapps ;;
      "repos/Owner/App/actions/runs/83/jobs?per_page=100") file=full83 ;;
      repos/Owner/App/actions/runs/8[12]/jobs?per_page=100) file="${path#*/runs/}"; file="full${file%%/*}" ;;
      "repos/Owner/App/actions/runs/7/attempts/"*"/jobs?per_page=100") file="${path#*/attempts/}"; file="jobs${file%%/*}" ;;
      *) echo "unexpected: $*" >&2; exit 2 ;;
    esac
    [ -e "$hub/$file" ] || { echo '{"message":"Not Found"}'; exit 1; }
    jq -r "$(after --jq)" "$hub/$file" ;;
  "release create")
    [[ " $* " == *" --draft "* && " $* " == *" --verify-tag "* ]] || { echo "not a draft: $*" >&2; exit 2; }
    echo "create draft $3" >>"$WORK/changes" ;;
  "release download") cp "$hub/files/$3/"* "$(after --dir)/" ;;
  "release edit")
    # Only the apps may become the "latest" release: there the installed ones look for a new version.
    case "$3 $*" in server-*" --draft=false --latest=false") ;; v*" --draft=false --latest") ;; *) echo "wrong way to publish: $*" >&2; exit 2 ;; esac
    echo "publish $3" >>"$WORK/changes"
    [ ! -e "$hub/stop" ] || exit 1
    jq --arg tag "$3" 'map(if .tag_name == $tag then .draft = false else . end)' "$hub/releases" >"$hub/new" && mv "$hub/new" "$hub/releases" ;;
  *) echo "unexpected: $*" >&2; exit 2 ;;
esac
FAKE
cat >"$WORK/bin/docker" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
file() { echo "$WORK/registry/$(tr '/:' '__' <<<"$1")"; }
case "$1 $2 $3" in
  "buildx imagetools inspect")
    [ ! -e "$WORK/registry/error" ] || { echo "ERROR: failed to authorize: 503" >&2; exit 1; }
    cat "$(file "$4")" 2>/dev/null || { echo "ERROR: $4: not found" >&2; exit 1; } ;;
  "buildx imagetools create")
    echo "name ${5##*:} ${6#*@}" >>"$WORK/changes"
    cp "$(file "$6")" "$(file "$5")" ;;
  *) echo "unexpected: $*" >&2; exit 2 ;;
esac
FAKE
# The public downloads: what is published, and "latest" is the release that was marked so.
cat >"$WORK/bin/curl" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
url="${*: -1}"
while [ "$1" != -o ]; do shift; done
[ -z "${GH_TOKEN:-}" ] || { echo "a token at a public address" >&2; exit 2; }
case "$url" in
  https://github.com/Owner/App/releases/latest/download/*) from="$(cat "$WORK/github/latest")/${url##*/}" ;;
  https://github.com/Owner/App/releases/download/*) from="${url#*/releases/download/}" ;;
  *) exit 2 ;;
esac
cp "$WORK/github/public/$from" "$2"
FAKE
chmod +x "$WORK"/bin/*

# The names release.sh looks for in the answer of GitHub, as they are in the two workflows.
WORKFLOWS="$(cd "$(dirname "$RELEASE")/../.github/workflows" && pwd)"
CHECK="The tag, the version and the changelog agree, and the full test passed"
DRAFT="The draft"
STEP="Nothing of this version is published"

# world: the run of the tag has passed, its draft holds the checked files, and 1.9.0 is what users have.
world() {
  local name
  rm -rf "$WORK/github" "$WORK/registry" "$WORK/checked" "$WORK/files"
  mkdir -p "$WORK/github/files/$TAG" "$WORK/github/public/$TAG" "$WORK/registry" "$WORK/checked" "$WORK/files"
  : >"$WORK/changes"
  for name in $NAMES; do echo "this is $name" >"$WORK/files/$name"; done
  jq -n --arg at "https://github.com/Owner/App/releases/download/$TAG/Remvanta-1.10.0" '{version: "1.10.0", platforms: {
    "darwin-aarch64": {signature: "s", url: ($at + "-macos-arm64.app.tar.gz")},
    "linux-x86_64": {signature: "s", url: ($at + "-x86_64.AppImage")},
    "windows-x86_64": {signature: "s", url: ($at + "-x64-Setup.exe")}}}' >"$WORK/files/latest.json"
  cp "$WORK/files/"* "$WORK/github/files/$TAG/"
  cp "$WORK/files/"* "$WORK/github/public/$TAG/"
  echo "$TAG" >"$WORK/github/latest"
  TAG=v1.10.0 bash "$RELEASE" sums "$WORK/files" >"$WORK/checked/sums.txt"
  # 1.9.0 comes after 1.10.0 when letters are compared.
  echo '[{"id": 2, "tag_name": "v1.10.0", "draft": true, "prerelease": false}, {"id": 1, "tag_name": "v1.9.0", "draft": false, "prerelease": false},
    {"id": 0, "tag_name": "v1.8.0", "draft": false, "prerelease": false}, {"id": 9, "tag_name": "v1.9.5", "draft": true, "prerelease": false}]' >"$WORK/github/releases"
  echo "{\"object\": {\"type\": \"commit\", \"sha\": \"$COMMIT\"}}" >"$WORK/github/ref"
  echo "{\"workflow_runs\": [{\"id\": 7, \"head_branch\": \"$TAG\", \"head_sha\": \"$COMMIT\", \"run_attempt\": 1, \"status\": \"completed\", \"conclusion\": \"success\"}]}" >"$WORK/github/runs"
  jq -n --arg check "$CHECK" --arg draft "$DRAFT" --arg step "$STEP" '{total_count: 3, jobs: [
    {name: $check, conclusion: "success", steps: [{name: $step, conclusion: "success"}]}, {name: "Linux app (AppImage)", conclusion: "success", steps: []},
    {name: $draft, conclusion: "success", steps: [{name: $step, conclusion: "success"}, {name: "The draft", conclusion: "success"}]}]}' >"$WORK/github/jobs1"
  echo "$A" >"$WORK/registry/${IMAGE//\//_}@${A/:/_}"
  echo "$B" >"$WORK/registry/${IMAGE//\//_}@${B/:/_}"
  echo "$B" >"$WORK/registry/${IMAGE//\//_}_latest"
}
change() { jq "$2" "$WORK/github/$1" >"$WORK/github/new" && mv "$WORK/github/new" "$WORK/github/$1"; }

expect() { # NAME WANT GOT
  if [ "$2" = "$3" ]; then echo "ok    $1"; else
    echo "FAIL  $1: want '$2', got '$3'" >&2
    cat "$WORK/log" >&2
    failed=1
  fi
}
# passes NAME CHANGES STEP...: it says yes, and this is all it changed ("; " between the changes).
passes() {
  local name="$1" want="$2" got=refused
  shift 2
  if bash "$RELEASE" "$@" >"$WORK/log" 2>&1; then got=passed; fi
  expect "$name" "passed: $want" "$got: $(sed 's/$/;/' "$WORK/changes" | tr '\n' ' ' | sed 's/; $//')"
}
# refuses NAME WORDS STEP...: it says no with these words, and has changed nothing.
refuses() {
  local name="$1" words="$2" got=passed
  shift 2
  if ! bash "$RELEASE" "$@" >"$WORK/log" 2>&1; then got=refused; fi
  if [ "$got" = refused ] && ! grep -qF "$words" "$WORK/log"; then got="refused for another reason"; fi
  expect "$name" "refused: " "$got: $(cat "$WORK/changes")"
}
PUBLISHED="publish v1.10.0"

# --- the files
world
passes "the files of a release" "" same "$WORK/files" "$WORK/checked"
echo x >>"$WORK/files/Remvanta-1.10.0-x64-Setup.exe"
refuses "a file with another sum" "not the files that were checked" same "$WORK/files" "$WORK/checked"
world; rm "$WORK/files/Remvanta-1.10.0-macos-arm64.zip"
refuses "a missing file" "not the files of a release" same "$WORK/files" "$WORK/checked"
world; : >"$WORK/files/something.txt"
refuses "a file too many" "not the files of a release" sums "$WORK/files"
world; : >"$WORK/files/latest.json"
refuses "an empty file" "latest.json is empty" sums "$WORK/files"
world
refuses "the apps with latest.json beside them" "not the files of a release" apps "$WORK/files" "$WORK/checked"
rm "$WORK/files/latest.json"
passes "the apps alone" "" apps "$WORK/files" "$WORK/checked"
echo x >>"$WORK/files/Remvanta-1.10.0-macos-arm64.zip"
refuses "an app with another sum" "not the files that were checked" apps "$WORK/files" "$WORK/checked"
world; : >"$WORK/checked/sums.txt"
refuses "no checked sums" "no checked sums" same "$WORK/files" "$WORK/checked"
world
for TAG in "" 1.10.0 v1.10 server-1.10.0 server-v1.10 xserver-v1.10.0 'v1.10.0;id' $'v1.10.0\nv1' v1.10.0-rc1; do refuses "the tag '$TAG'" "not a version tag" sums "$WORK/files"; done
TAG=v1.10.0

# --- the draft
echo notes >"$WORK/notes"
passes "a draft takes the place of an earlier one" "delete 2; create draft v1.10.0" draft "$WORK/notes" "$WORK/files"
world; change releases 'map(select(.id != 2))'
passes "the first draft" "create draft v1.10.0" draft "$WORK/notes" "$WORK/files"
world; change releases 'map(.draft = false)'
refuses "a published version gets no new files" "is published already" draft "$WORK/notes" "$WORK/files"
world; rm "$WORK/files/latest.json"
refuses "a draft without latest.json" "not the files of a release" draft "$WORK/notes" "$WORK/files"
world; : >"$WORK/github/error"
refuses "a draft while GitHub gives no answer" "GitHub does not say" draft "$WORK/notes" "$WORK/files"
world; mkdir -p "$WORK/github/files/v1.9.0"
for name in Remvanta-1.9.0-x86_64.AppImage Remvanta-1.9.0-x64-Setup.exe Remvanta-1.9.0-macos-arm64.zip; do echo old >"$WORK/github/files/v1.9.0/$name"; done
passes "the version before" "" before "$WORK/before"
expect "is 1.9.0, not a draft and not the oldest" 1.9.0 "$(cat "$WORK/log")"
rm "$WORK/github/files/v1.9.0/Remvanta-1.9.0-x64-Setup.exe" "$WORK/before/Remvanta-1.9.0-x64-Setup.exe"
refuses "the version before lacks a file" "1.9.0 has no" before "$WORK/before"

# --- the run of the tag
world
passes "the run of the tag passed" "" passed
expect "and is named" 7 "$(cat "$WORK/log")"
echo '{"object": {"type": "tag", "sha": "1"}}' >"$WORK/github/ref"
echo "{\"object\": {\"type\": \"commit\", \"sha\": \"$COMMIT\"}}" >"$WORK/github/tag"
passes "a tag with a message" "" passed
world; change runs '.workflow_runs[0].conclusion = "failure"'
refuses "the run failed" "has not passed" passed
world; change runs '.workflow_runs[0] |= (.status = "in_progress" | .conclusion = null)'
refuses "the run still runs" "has not passed" passed
world; change runs '.workflow_runs[0].head_sha = "d"'
refuses "the run was for another commit" "has not passed" passed
world; change runs '.workflow_runs[0].head_branch = "main"'
refuses "the run was not for the tag" "has not passed" passed
world; change runs '.workflow_runs += [.workflow_runs[0] | .id = 8 | .conclusion = "failure"]'
refuses "a newer run failed" "has not passed" passed
world; change runs '.workflow_runs = []'
refuses "no run" "has not passed" passed
world; change jobs1 '.jobs[1].conclusion = "skipped"'
refuses "a job was skipped" "not every job" passed
world; change jobs1 '.total_count = 0 | .jobs = []'
refuses "no jobs" "not every job" passed

# --- the run started again
again() { # what the second attempt did: a change of the first one's jobs
  world
  change runs '.workflow_runs[0] |= (.run_attempt = 2 | .conclusion = "failure")'
  jq "$1" "$WORK/github/jobs1" >"$WORK/github/jobs2"
}
BEGUN='(.jobs[0] | .conclusion, .steps[0].conclusion) = "failure" | (.jobs[1:][] | .conclusion) = "skipped" | (.jobs[1:][] | .steps) = []'
again "$BEGUN"
passes "run again after publishing had begun, which made nothing" "" passed
passes "and publishing goes on" "$PUBLISHED" publish "$WORK/checked"
again '(.jobs[2] | .conclusion, .steps[0].conclusion) = "failure" | .jobs[2].steps[1].conclusion = "skipped"'
passes "a build and the draft run again after publishing had begun" "" passed
again "$BEGUN"; change jobs1 '.jobs[1].conclusion = "failure"'
refuses "run again, and the attempt before had not passed" "not every job" passed
again '.jobs[1].conclusion = "failure" | .jobs[2].conclusion = "skipped"'
refuses "run again, and a build failed" "ended with failure" passed
again '.jobs += [{"name": "a check", "conclusion": "failure", "steps": []}] | .total_count = 4'
refuses "run again with a new draft, and a check failed" "ended with failure" passed
again '(.jobs[2] | .conclusion, .steps[1].conclusion) = "failure"'
refuses "run again, and the draft failed after the question" "ended with failure" passed
again "$BEGUN"; rm "$WORK/github/jobs2"
refuses "GitHub does not say what the second attempt did" "does not say what attempt 2" passed
for part in server apps; do
  expect "release-$part.yml has these names" "1 1 2" "$(for name in "The tag.* agree, and the full test passed" "$DRAFT" "$STEP"; do grep -c "name: $name\$" "$WORKFLOWS/release-$part.yml"; done | tr '\n' ' ' | sed 's/ $//')"
done

# --- the full test before a release
NOTYET="full test has not passed"
world; echo '{"workflow_runs": [{"id": 81}, {"id": 82}]}' >"$WORK/github/full"
echo '{"total_count": 2, "jobs": [{"conclusion": "success"}, {"conclusion": "skipped"}]}' >"$WORK/github/full81"
echo '{"total_count": 2, "jobs": [{"conclusion": "success"}, {"conclusion": "success"}]}' >"$WORK/github/full82"
passes "the full test passed, with every job" "" tested "$COMMIT"
cp "$WORK/github/full81" "$WORK/github/full82"
refuses "a skipped job is no proof" "$NOTYET" tested "$COMMIT"
# The session tests are in the full test of both parts. Only they may be missing, and only when they passed for this commit in the other one.
echo '{"total_count": 3, "jobs": [{"conclusion": "success"}, {"conclusion": "success"}, {"name": "sessions", "conclusion": "skipped"}]}' >"$WORK/github/full82"
refuses "the sessions were left out, and nobody knows of them" "$NOTYET" tested "$COMMIT"
echo '{"workflow_runs": [{"id": 83}]}' >"$WORK/github/othersserver"
echo '{"total_count": 2, "jobs": [{"name": "sessions / one", "conclusion": "success"}, {"name": "sessions / two", "conclusion": "success"}]}' >"$WORK/github/full83"
passes "the sessions passed in the full test of the server" "" tested "$COMMIT"
change full83 '.jobs[1].conclusion = "failure"'
refuses "one of the sessions failed there" "$NOTYET" tested "$COMMIT"
change full83 '.jobs[1].conclusion = "success"'; change full82 '.jobs[1] = {"name": "mac", "conclusion": "skipped"}'
refuses "another job was left out too" "$NOTYET" tested "$COMMIT"
rm "$WORK/github/othersserver"
echo '{"total_count": 0, "jobs": []}' >"$WORK/github/full82"
refuses "a run without jobs is no proof" "$NOTYET" tested "$COMMIT"
echo '{"workflow_runs": []}' >"$WORK/github/full"
refuses "no full test" "$NOTYET" tested "$COMMIT"
rm "$WORK/github/full"
refuses "GitHub does not say" "does not say" tested "$COMMIT"
refuses "no commit" "no commit" tested main

# --- before something is built
world
passes "nothing of the version is published" "" open
world; change releases 'map(.draft = false)'
refuses "the version is published" "is published already" open
world; : >"$WORK/github/error"
refuses "GitHub says nothing about the version" "GitHub does not say" open
world; rm "$WORK/github/ref"
refuses "no tag" "there is no tag" passed
world; : >"$WORK/github/error"
refuses "GitHub gives no answer" "there is no tag" passed

# --- publishing
world
passes "publishing" "$PUBLISHED" publish "$WORK/checked"
: >"$WORK/changes"
passes "publishing again changes nothing" "" publish "$WORK/checked"
world; : >"$WORK/github/stop"
if bash "$RELEASE" publish "$WORK/checked" >"$WORK/log" 2>&1; then expect "GitHub fails" refused passed; fi
rm "$WORK/github/stop"; : >"$WORK/changes"
passes "and it can be started again" "$PUBLISHED" publish "$WORK/checked"
world; echo x >>"$WORK/github/files/$TAG/Remvanta-1.10.0-x86_64.AppImage"
refuses "the draft holds another file" "not the files that were checked" publish "$WORK/checked"
world; rm "$WORK/github/files/$TAG/latest.json"
refuses "the draft misses a file" "not the files of a release" publish "$WORK/checked"
world; : >"$WORK/github/files/$TAG/extra"
refuses "the draft holds a file too many" "not the files of a release" publish "$WORK/checked"
world; change releases 'map(select(.id != 2))'
refuses "there is no draft" "no draft and no release" publish "$WORK/checked"
world; change releases '. + [.[0] | .id = 3]'
refuses "there are two drafts" "more than one" publish "$WORK/checked"
world; change releases '. + [{"id": 5, "tag_name": "v1.11.0", "draft": false, "prerelease": false}]'
refuses "a newer version is out" "1.11.0 is published" publish "$WORK/checked"
world; change releases '. + [{"id": 5, "tag_name": "server-v1.11.0", "draft": false, "prerelease": false}]'
passes "a newer server is no newer app" "$PUBLISHED" publish "$WORK/checked"
world; : >"$WORK/github/error"
refuses "GitHub gives no answer" "GitHub does not say" publish "$WORK/checked"

# --- what everybody gets
public() { # the world after publishing
  world
}
public
passes "everybody gets the checked files" "" look "$WORK/checked"
WRONG="not what was checked"
public; rm "$WORK/github/public/$TAG/Remvanta-1.10.0-macos-arm64.zip"
refuses "a download is missing" "$WRONG" look "$WORK/checked"
public; echo x >>"$WORK/github/public/$TAG/Remvanta-1.10.0-macos-arm64.zip"
refuses "a download is another file" "$WRONG" look "$WORK/checked"
public; mkdir "$WORK/github/public/v1.9.0"; echo old >"$WORK/github/public/v1.9.0/latest.json"; echo v1.9.0 >"$WORK/github/latest"
refuses "the apps still see the version before" "$WRONG" look "$WORK/checked"
for edit in 'del(.platforms["windows-x86_64"])' '.platforms["linux-x86_64"].signature = ""' '.platforms["linux-x86_64"].url = .platforms["windows-x86_64"].url' '.version = "1.9.0"'; do
  public
  jq "$edit" "$WORK/files/latest.json" >"$WORK/new" && cp "$WORK/new" "$WORK/files/latest.json"
  cp "$WORK/files/latest.json" "$WORK/github/public/$TAG/"
  bash "$RELEASE" sums "$WORK/files" >"$WORK/checked/sums.txt"
  refuses "latest.json with $edit" "$WRONG" look "$WORK/checked"
done

# --- a version that is out, for trying the checks
public; change releases 'map(select(.id == 2) | .draft = false | .assets = [{"name": "b", "digest": "sha256:22"}, {"name": "a", "digest": "sha256:11"}])'
passes "a published version can be checked" "" published "$WORK/out"
expect "with its sums" "11  a 22  b" "$(cat "$WORK/out/sums.txt" | tr '\n' ' ' | sed 's/ $//')"
world
refuses "a draft is not checked like that" "is not published" published "$WORK/out"

# --- the notes and the newest app
notes() { bash "$RELEASE" notes 2>&1 | tr -s '\n' ' ' | sed 's/^ //; s/ $//'; }
mkdir "$WORK/log-of-changes"; cd "$WORK/log-of-changes"
printf '%s\n' '# Changelog' '' '## Unreleased app' '' '- X' '' '## Server 1.10.0 (2027-01-02)' '' '- S' '' '## App 1.10.0 (2027-01-01)' '' '- A' '' '## App 1.10.01' '- no' '## 1.9.0 (2026-01-01)' '- old' >CHANGELOG.md
expect "the notes of the app" "- A" "$(notes)"
expect "the notes of the server" "- S" "$(TAG=server-v1.10.0 notes)"
export TAG=server-v1.10.1
refuses "a version without notes" "has no entry" notes
world
expect "the newest app that is out" 1.9.0 "$(bash "$RELEASE" app)"

# --- the server: an image, a release without files, and never the "latest" one
TAG=server-v1.10.0
server() { # the image is checked, its draft is there, and the server before is 1.9.0. The newest app is 1.12.0.
  world
  rm -r "$WORK/files" "$WORK/checked/sums.txt"
  echo "$IMAGE@$A" >"$WORK/checked/image.txt"
  echo '[{"id": 2, "tag_name": "server-v1.10.0", "draft": true, "prerelease": false}, {"id": 1, "tag_name": "server-v1.9.0", "draft": false, "prerelease": false},
    {"id": 0, "tag_name": "v0.16.0", "draft": false, "prerelease": false}, {"id": 9, "tag_name": "v1.12.0", "draft": false, "prerelease": false}]' >"$WORK/github/releases"
  mkdir -p "$WORK/github/public/v1.12.0"; echo "{}" >"$WORK/github/public/v1.12.0/latest.json"; echo v1.12.0 >"$WORK/github/latest"
}
SERVED="name 1.10.0 $A; publish server-v1.10.0; name latest $A"
server
passes "a server is published, and not as the latest release" "$SERVED" publish "$WORK/checked"
expect "the image has both names" "$A $A" "$(cat "$WORK/registry/ghcr.io_owner_app_1.10.0") $(cat "$WORK/registry/ghcr.io_owner_app_latest")"
: >"$WORK/changes"
passes "again it changes nothing" "name latest $A" publish "$WORK/checked"
: >"$WORK/changes"
passes "everybody gets it, and the apps still find theirs" "" look "$WORK/checked"
: >"$WORK/changes"; rm "$WORK/github/public/v1.12.0/latest.json"
refuses "the apps find no latest.json any more" "not what was checked" look "$WORK/checked"
server; echo "$A" >"$WORK/registry/ghcr.io_owner_app_1.10.0"
refuses "the latest image is another one" "not what was checked" look "$WORK/checked"
server; : >"$WORK/github/stop"
if bash "$RELEASE" publish "$WORK/checked" >"$WORK/log" 2>&1; then expect "GitHub fails half way" refused passed; fi
expect "then the image is not the latest one yet" "$B" "$(cat "$WORK/registry/ghcr.io_owner_app_latest")"
rm "$WORK/github/stop"; : >"$WORK/changes"
passes "and it goes on where it was" "publish server-v1.10.0; name latest $A" publish "$WORK/checked"
server; echo "$IMAGE@$(printf 'sha256:%064d' 1)" >"$WORK/checked/image.txt"
refuses "the checked image is gone" "not in the registry" publish "$WORK/checked"
server; echo "$B" >"$WORK/registry/ghcr.io_owner_app_1.10.0"
refuses "the version's name is on another image" "$IMAGE:1.10.0 is another image already" publish "$WORK/checked"
for image in "$IMAGE:1.10.0" "ghcr.io/other/app@$A" "$IMAGE@$A x" ""; do
  server; echo "$image" >"$WORK/checked/image.txt"
  refuses "'$image' is no checked image" "not a checked image" publish "$WORK/checked"
done
server; : >"$WORK/registry/error"
refuses "the registry gives no answer" "gives no answer" publish "$WORK/checked"
server; change releases 'map(if .id == 1 then .tag_name = "server-v1.11.0" else . end)'
refuses "a newer server is out" "1.11.0 is published" publish "$WORK/checked"
server
passes "nothing of the server is published" "" open
echo "$A" >"$WORK/registry/ghcr.io_owner_app_1.10.0"
refuses "the image has the version's name already" "Start publish.yml again" open
server; : >"$WORK/registry/error"
refuses "the registry says nothing about the version" "gives no answer" open
server; change releases 'map(.draft = false)'
refuses "the server is published" "is published already" open
server
expect "the server before" 1.9.0 "$(bash "$RELEASE" before)"
change releases 'map(select(.id != 1))'
expect "before the first server of its own it is the last one for both" 0.16.0 "$(bash "$RELEASE" before)"
server
passes "the draft of a server has no files" "delete 2; create draft server-v1.10.0" draft "$WORK/notes"
server
passes "the run of the server's tag passed" "" passed
change runs '.workflow_runs[0].head_branch = "v1.10.0"'
refuses "the run was for the app's tag" "has not passed" passed
cp "$WORK/github/jobs1" "$WORK/github/full82"; echo '{"workflow_runs": [{"id": 82}]}' >"$WORK/github/full"
refuses "the full test of the apps is no proof for the server" "does not say" tested "$COMMIT"
mv "$WORK/github/full" "$WORK/github/fullserver"
passes "its own is" "" tested "$COMMIT"
for step in "sums $WORK" "fetch $WORK" "published $WORK"; do
  # shellcheck disable=SC2086 # the step and its folder
  refuses "a server has no files: $step" "scripts/release.sh" $step
done

[ "$failed" = 0 ] || { echo "release test failed" >&2; exit 1; }
echo "release test passed"
