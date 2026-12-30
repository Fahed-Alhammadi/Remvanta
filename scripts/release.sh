#!/usr/bin/env bash
# The steps of a release that have to be right: what is in the draft, whether it may be published, and publishing it.
# The server and the apps are released apart (docs/adr/0025). TAG says which one it is:
#
#   server-v0.17.0   the server: an image, and a release on GitHub without files. Never the "latest" one there.
#   v0.17.0          the apps: five files, and the "latest" release, where every installed app looks for a new version.
#
# .github/workflows/release-server.yml, release-apps.yml, release-check.yml and publish.yml call it; CONTRIBUTING.md
# says how a release goes.
#
#   scripts/release.sh tested <commit>        refuses unless the full test of this part passed for it, with every job
#   scripts/release.sh open                   refuses when TAG is published, or its image has the version's name already
#   scripts/release.sh notes                  prints this version's part of CHANGELOG.md
#   scripts/release.sh app                    prints the newest published version of the app
#   scripts/release.sh passed                 prints the run that made TAG; refuses unless every job passed
#   scripts/release.sh publish <checked>      publishes TAG when it is what was checked
#   scripts/release.sh look <checked>         what everybody gets now is what was checked
#
# Only for the server:
#   scripts/release.sh draft <notes>          makes the draft of TAG, in the place of an older draft of it
#   scripts/release.sh before                 prints the published version before
#   scripts/release.sh image <checked>        prints the checked image, NAME@DIGEST
# Only for the apps:
#   scripts/release.sh draft <notes> <folder> the same, with the files
#   scripts/release.sh before <folder>        the same, and downloads that version's files
#   scripts/release.sh sums <folder>          prints the SHA-256 of each file; refuses when one is missing or too many
#   scripts/release.sh same <folder> <checked> the folder holds exactly the files named in <checked>/sums.txt
#   scripts/release.sh apps <folder> <checked> the same for the apps alone: the folder has no latest.json
#   scripts/release.sh fetch <folder>         downloads the files of TAG, from the draft or the published release
#   scripts/release.sh published <checked>    writes <checked> for a version that is out (for a rehearsal)
#
# <checked> is the folder with image.txt (server) or sums.txt (apps), which the run of the tag keeps as its artifact "sums".
# Reads TAG and GITHUB_REPOSITORY, and GH_TOKEN for gh. A draft is seen only with the right "contents: write".
# Tested by scripts/release-test.sh. Needs bash; most steps need gh, those of the server also docker buildx.
set -euo pipefail

refuse() {
  echo "::error::$*" >&2
  exit 1
}
case "${TAG:-}" in server-*) PART=server ;; *) PART=apps ;; esac
[[ "${TAG:-}" =~ ^(server-)?v[0-9]+\.[0-9]+\.[0-9]+$ ]] || refuse "TAG is not a version tag such as v0.17.0 or server-v0.17.0: '${TAG:-}'"
VERSION="${TAG##*v}"
if [ "$PART" = server ]; then TITLE="Remvanta server $VERSION" HEADING="Server $VERSION"; else TITLE="Remvanta $VERSION" HEADING="App $VERSION"; fi
# Up to this version one release was for both.
TOGETHER=0.16.0
: "${GITHUB_REPOSITORY:?}"
IMAGE="ghcr.io/$(tr '[:upper:]' '[:lower:]' <<<"$GITHUB_REPOSITORY")"
DOWNLOADS="https://github.com/$GITHUB_REPOSITORY/releases"
PAUSE="${REMVANTA_RELEASE_PAUSE:-15}" # seconds between two looks at something GitHub may show a little later

# Every release of the apps holds these and nothing else.
names() {
  printf '%s\n' "Remvanta-$VERSION-macos-arm64.app.tar.gz" "Remvanta-$VERSION-macos-arm64.zip" \
    "Remvanta-$VERSION-x64-Setup.exe" "Remvanta-$VERSION-x86_64.AppImage" latest.json
}
hash_of() { if command -v sha256sum >/dev/null; then sha256sum <"$1"; else shasum -a 256 <"$1"; fi | cut -d' ' -f1; }

sums() { # FOLDER [apps]
  local name there wanted
  wanted="$(names)"
  if [ "${2:-}" = apps ]; then wanted="$(grep -v '^latest\.json$' <<<"$wanted")"; fi
  there="$(cd "$1" && find . -mindepth 1 | sed 's,^\./,,' | LC_ALL=C sort)"
  [ "$there" = "$(LC_ALL=C sort <<<"$wanted")" ] || refuse "these are not the files of a release: $(tr '\n' ' ' <<<"$there")"
  while read -r name; do
    [ -s "$1/$name" ] || refuse "$name is empty"
    echo "$(hash_of "$1/$name")  $name"
  done <<<"$wanted"
}

same() { # FOLDER CHECKED [apps]
  local now checked
  now="$(sums "$1" "${3:-}")" || exit 1
  [ -s "$2/sums.txt" ] || refuse "there are no checked sums in $2"
  checked="$(tr -d '\r' <"$2/sums.txt")"
  if [ "${3:-}" = apps ]; then checked="$(grep -v '  latest\.json$' <<<"$checked")"; fi
  [ "$now" = "$checked" ] || refuse "these are not the files that were checked:"$'\n'"$(diff <(echo "$now") <(echo "$checked") || true)"
  echo "The files are the checked ones."
}

checked_image() { # CHECKED
  local image
  image="$(cat "$1/image.txt")" || refuse "there is no checked image in $1"
  [[ "$image" =~ ^"$IMAGE"@sha256:[0-9a-f]{64}$ ]] || refuse "this is not a checked image of $IMAGE: $image"
  echo "$image"
}

# release_of: prints "ID draft" or "ID published" for each release of the tag. Only that is an answer: on an error gh
# prints what GitHub said.
release_of() {
  local answer
  answer="$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases?per_page=100" \
    --jq ".[] | select(.tag_name == \"$TAG\") | \"\(.id) \(if .draft then \"draft\" else \"published\" end)\"")" || refuse "GitHub does not say which releases there are"
  [ -z "$answer" ] || ! grep -qvE '^[0-9]+ (draft|published)$' <<<"$answer" || refuse "GitHub answered: $answer"
  echo "$answer"
}

# versions: the published versions of the server or of the apps, oldest first. Up to TOGETHER they are the same.
versions() { # server|apps
  local answer
  answer="$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases?per_page=100" \
    --jq '.[] | select(.draft == false and .prerelease == false) | .tag_name')" || refuse "GitHub does not say which versions are published"
  {
    if [ "$1" = server ]; then
      sed -nE 's/^server-v([0-9]+\.[0-9]+\.[0-9]+)$/\1/p' <<<"$answer"
      while read -r one; do if [ -n "$one" ] && ! older "$TOGETHER" "$one"; then echo "$one"; fi; done \
        <<<"$(sed -nE 's/^v([0-9]+\.[0-9]+\.[0-9]+)$/\1/p' <<<"$answer")"
    else
      sed -nE 's/^v([0-9]+\.[0-9]+\.[0-9]+)$/\1/p' <<<"$answer"
    fi
  } | sort -V
}
app() {
  local version
  version="$(versions apps | tail -1)" || exit 1
  [ -n "$version" ] || refuse "no app is published"
  echo "$version"
}
notes() {
  local notes
  notes="$(awk -v heading="## $HEADING " 'index($0, "## ") == 1 {on = index($0, heading) == 1; next} on' CHANGELOG.md)"
  [ -n "${notes//[[:space:]]/}" ] || refuse "CHANGELOG.md has no entry that begins with '## $HEADING '"
  echo "$notes"
}
older() { [ "$1" != "$2" ] && [ "$(printf '%s\n' "$1" "$2" | sort -V | head -1)" = "$1" ]; }

# still_open: asked before anything is built, and again before the kept sums are written over. After publish.yml has begun,
# another build of the same version could never be published, and would stand in the way of the one that was checked.
still_open() {
  local releases named
  releases="$(release_of)" || exit 1
  if grep -q ' published$' <<<"$releases"; then refuse "$TAG is published already. Its files are never replaced: use the next version number."; fi
  if [ "$PART" = server ]; then
    named="$(digest_of "$IMAGE:$VERSION")" || exit 1
    [ "$named" = none ] || refuse "publishing $TAG has begun: its image has the name $VERSION. Start publish.yml again, not this run."
  fi
  echo "Nothing of $VERSION is published."
}

tested() { # COMMIT
  local runs run jobs all passed left
  [[ "$1" =~ ^[0-9a-f]{40}$ ]] || refuse "this is no commit: $1"
  runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/full-$PART.yml/runs?head_sha=$1&status=success&per_page=100" --jq '.workflow_runs[].id')" \
    || refuse "GitHub does not say whether the full test passed"
  while read -r run; do
    [[ "$run" =~ ^[0-9]+$ ]] || continue
    # A run can be green with a job that was skipped. A skipped test is no test. Only the session tests may be missing: they are in
    # the full test of both parts, and then they must have passed for this same commit in the other one.
    jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" \
      --jq '"\(.total_count) \([.jobs[] | select(.conclusion == "success")] | length) \([.jobs[] | select(.conclusion == "skipped" and .name == "sessions")] | length)"')" || refuse "GitHub does not say which jobs of run $run passed"
    [[ "$jobs" =~ ^[1-9][0-9]*\ [1-9][0-9]*\ [01]$ ]] || continue
    read -r all passed left <<<"$jobs"
    if [ "$all" = $((passed + left)) ] && { [ "$left" = 0 ] || "$(dirname "$0")/sessions.sh" "$1"; }; then
      echo "The full test passed: run $run."
      return
    fi
  done <<<"$runs"
  refuse "the full test has not passed for $1. Start it (gh workflow run full-$PART.yml --ref main), wait for green, then run this again"
}

draft() { # NOTES [FOLDER]
  local releases id state files=()
  if [ "$PART" = apps ]; then
    sums "$2" >/dev/null
    files=("$2"/*)
  fi
  [ -s "$1" ] || refuse "there are no notes"
  releases="$(release_of)" || exit 1
  if grep -q ' published$' <<<"$releases"; then refuse "$TAG is published already. Its files are never replaced: use the next version number."; fi
  # Of an earlier try of the same run. Its tag stays.
  while read -r id state; do
    [ -n "$id" ] || continue
    echo "Deleting the $state $id of an earlier try."
    gh api -X DELETE "repos/$GITHUB_REPOSITORY/releases/$id" >/dev/null
  done <<<"$releases"
  gh release create "$TAG" --repo "$GITHUB_REPOSITORY" --draft --verify-tag --title "$TITLE" --notes-file "$1" "${files[@]}"
}

one_release() {
  local releases
  releases="$(release_of)" || exit 1
  [ -n "$releases" ] || refuse "there is no draft and no release of $TAG"
  [ "$(wc -l <<<"$releases")" -eq 1 ] || refuse "there is more than one draft or release of $TAG"
  echo "$releases"
}

fetch() { # FOLDER
  one_release >/dev/null
  mkdir -p "$1"
  gh release download "$TAG" --repo "$GITHUB_REPOSITORY" --dir "$1" --clobber
}

before() { # [FOLDER]
  local version="" one all
  all="$(versions "$PART")" || exit 1
  for one in $all; do if older "$one" "$VERSION"; then version="$one"; fi; done
  [ -n "$version" ] || refuse "there is no published version before $VERSION"
  if [ "$PART" = server ]; then
    echo "$version"
    return
  fi
  mkdir -p "$1"
  gh release download "v$version" --repo "$GITHUB_REPOSITORY" --dir "$1" --clobber --pattern '*.AppImage' --pattern '*-Setup.exe' --pattern '*.zip' >&2
  for one in "Remvanta-$version-x86_64.AppImage" "Remvanta-$version-x64-Setup.exe" "Remvanta-$version-macos-arm64.zip"; do
    [ -s "$1/$one" ] || refuse "$version has no $one"
  done
  echo "$version"
}

# digest_of: the digest behind a name in the registry, or "none". An error that is not "not found" is no answer.
digest_of() { # IMAGE
  local digest error
  error="$(mktemp)"
  if digest="$(docker buildx imagetools inspect "$1" --format '{{.Manifest.Digest}}' 2>"$error")"; then
    rm "$error"
    [[ "$digest" =~ ^sha256:[0-9a-f]{64}$ ]] || refuse "the registry answered for $1: $digest"
    echo "$digest"
  elif grep -qE ': not found$' "$error"; then
    rm "$error"
    echo none
  else
    refuse "the registry gives no answer for $1: $(cat "$error")"
  fi
}

published() { # CHECKED
  local release
  release="$(one_release)" || exit 1
  [[ "$release" == *" published" ]] || refuse "$TAG is not published: only the run of its tag checks a draft"
  mkdir -p "$1"
  gh api "repos/$GITHUB_REPOSITORY/releases/${release% *}" --jq '.assets[] | "\(.digest | ltrimstr("sha256:"))  \(.name)"' | LC_ALL=C sort -k2 >"$1/sums.txt"
}

# made_nothing: this attempt ended before it could change the draft or the kept sums. True only when still_open refused it:
# in the first job, or in the job of the draft. Both names are those in the two workflows (release-test.sh compares them).
made_nothing() { # RUN ATTEMPT
  local answer
  answer="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$1/attempts/$2/jobs?per_page=100" --jq '
    ([.jobs[] | select(any(.steps[]?; .name == "Nothing of this version is published" and .conclusion == "failure"))] | length > 0)
    and ([.jobs[] | select(.name == "The draft")
      | .conclusion == "skipped" or any(.steps[]?; .name == "Nothing of this version is published" and .conclusion == "failure")] == [true])')" \
    || refuse "GitHub does not say what attempt $2 of run $1 did"
  [ "$answer" = true ]
}

passed() {
  local object commit run attempt last end jobs
  object="$(gh api "repos/$GITHUB_REPOSITORY/git/ref/tags/$TAG" --jq '"\(.object.type) \(.object.sha)"')" || refuse "there is no tag $TAG"
  if [[ "$object" == "tag "* ]]; then
    object="$(gh api "repos/$GITHUB_REPOSITORY/git/tags/${object#* }" --jq '"\(.object.type) \(.object.sha)"')" || refuse "the tag $TAG cannot be read"
  fi
  commit="${object#commit }"
  [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || refuse "the tag $TAG names no commit: $object"
  run="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/release-$PART.yml/runs?event=push&branch=$TAG&per_page=100" \
    --jq "[.workflow_runs[] | select(.head_branch == \"$TAG\" and .head_sha == \"$commit\")] | sort_by(.id) | last | \"\(.id) \(.run_attempt) \(.status) \(.conclusion)\"")" \
    || refuse "GitHub does not say how the run of $TAG ended"
  [[ "$run" =~ ^[0-9]+\ [0-9]+\ completed\ (success|failure)$ ]] || refuse "the run of $TAG has not passed (run, attempt, state, end): $run"
  read -r run last _ end <<<"$run"
  attempt="$last"
  # Somebody ran the whole run again after publishing had begun: still_open refused it, so it is red and made no draft. The
  # attempt before it is then the one that made the draft. Its sums are there only as long as GitHub keeps the artifacts of an
  # earlier attempt; when they are gone, publish.yml stops at the download and changes nothing (CONTRIBUTING.md, "Make a release").
  while [ "$attempt" -gt 1 ] && made_nothing "$run" "$attempt"; do attempt=$((attempt - 1)); done
  [ "$end" = success ] || [ "$attempt" -lt "$last" ] || refuse "the run of $TAG has not passed: run $run ended with $end"
  # A run can be green with a job that was skipped. A skipped check is no check.
  jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/attempts/$attempt/jobs?per_page=100" \
    --jq '"\(.total_count) \([.jobs[] | select(.conclusion == "success")] | length)"')" || refuse "GitHub does not say which jobs of run $run passed"
  [[ "$jobs" =~ ^[1-9][0-9]*\ [0-9]+$ ]] && [ "${jobs% *}" = "${jobs#* }" ] || refuse "the run of $TAG has not passed: not every job of run $run, attempt $attempt (all, passed: $jobs)"
  echo "$run"
}

name_image() { # NAME DIGEST
  docker buildx imagetools create --tag "$1" "$IMAGE@$2"
  [ "$(digest_of "$1")" = "$2" ] || refuse "$1 is not the checked image after it was given that name"
}

# publish: first every question, then the changes. After a stop half way it goes on where it was.
publish() { # CHECKED
  local release newest
  release="$(one_release)" || exit 1
  newest="$(versions "$PART" | tail -1)" || exit 1
  if [ -n "$newest" ] && older "$VERSION" "$newest"; then refuse "$newest is published, which is newer: $VERSION would take its place as the latest one"; fi
  "publish_$PART" "$1" "${release#* }"
  echo "$TITLE is published."
}
publish_apps() { # CHECKED STATE
  local folder
  folder="$(mktemp -d)"
  fetch "$folder"
  same "$folder" "$1"
  rm -r "$folder"
  if [ "$2" = draft ]; then gh release edit "$TAG" --repo "$GITHUB_REPOSITORY" --draft=false --latest; fi
}
publish_server() { # CHECKED STATE
  local image digest named
  image="$(checked_image "$1")" || exit 1
  digest="${image#*@}"
  [ "$(digest_of "$image")" = "$digest" ] || refuse "the checked image is not in the registry: $image"
  named="$(digest_of "$IMAGE:$VERSION")" || exit 1
  [ "$named" = none ] || [ "$named" = "$digest" ] || refuse "$IMAGE:$VERSION is another image already: $named"
  # The release names the image of its version, so that comes first.
  if [ "$named" = none ]; then name_image "$IMAGE:$VERSION" "$digest"; fi
  # Not the latest one: there every installed app looks for latest.json, and a release of the server has none.
  if [ "$2" = draft ]; then gh release edit "$TAG" --repo "$GITHUB_REPOSITORY" --draft=false --latest=false; fi
  name_image "$IMAGE:latest" "$digest"
}

get() { curl -fsSL --retry 3 --max-time 600 -o "$2" "$1"; }

# seen: one look at what everybody gets, without any right.
seen_apps() { # CHECKED FOLDER
  local name
  for name in $(names); do get "$DOWNLOADS/download/$TAG/$name" "$2/$name" || return 1; done
  (same "$2" "$1") || return 1
  # The apps ask this address, whatever the newest version is.
  get "$DOWNLOADS/latest/download/latest.json" "$2.json" || return 1
  cmp "$2.json" "$2/latest.json" || return 1
  # Exactly the three systems, each with its own file of this release and a signature.
  jq -e --arg version "$VERSION" --arg at "$DOWNLOADS/download/$TAG/Remvanta-$VERSION" '
    .version == $version and ([.platforms[].signature | strings | length > 0] == [true, true, true])
    and (.platforms | map_values(.url)) == {"darwin-aarch64": ($at + "-macos-arm64.app.tar.gz"),
      "linux-x86_64": ($at + "-x86_64.AppImage"), "windows-x86_64": ($at + "-x64-Setup.exe")}' "$2.json" >/dev/null \
    || { echo "latest.json does not name the three apps of $VERSION"; return 1; }
}
seen_server() { # CHECKED FOLDER
  local digest
  digest="$(checked_image "$1")" && digest="${digest#*@}"
  [ "$(digest_of "$IMAGE:$VERSION")" = "$digest" ] && [ "$(digest_of "$IMAGE:latest")" = "$digest" ] || { echo "the image's names do not both lead to $digest"; return 1; }
  # The installed apps must still find theirs.
  get "$DOWNLOADS/latest/download/latest.json" "$2.json" || { echo "the installed apps find no latest.json any more"; return 1; }
}
look() { # CHECKED
  local folder tries=1
  folder="$(mktemp -d)"
  mkdir "$folder/files"
  until "seen_$PART" "$1" "$folder/files"; do
    [ "$tries" -lt 8 ] || refuse "what everybody gets now is not what was checked"
    tries=$((tries + 1))
    sleep "$PAUSE" # GitHub's copies of the old version can live a little longer
  done
  rm -r "$folder"
  echo "Everybody gets $TITLE."
}

step="${1:-}"
case "$PART $step $#" in
  *" tested 2" | *" passed 1" | *" publish 2" | *" look 2" | *" notes 1" | *" app 1" | "server draft 2" | "server before 1") "$@" ;;
  "apps draft 3" | "apps before 2" | "apps sums 2" | "apps same 3" | "apps fetch 2" | "apps published 2") "$@" ;;
  "apps apps 3") same "$2" "$3" apps ;;
  *" open 1") still_open ;;
  "server image 2") checked_image "$2" ;;
  *) sed -n 's/^#   //p' "$0" >&2 && exit 64 ;;
esac
