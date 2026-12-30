#!/usr/bin/env bash
# The steps of a release that have to be right: what is in the draft, whether it may be published, and publishing it.
# .github/workflows/release.yml, release-check.yml and publish.yml call it; CONTRIBUTING.md says how a release goes.
#
#   scripts/release.sh sums <folder>                   prints the SHA-256 of each file; refuses when one is missing or too many
#   scripts/release.sh same <folder> <checked>         the folder holds exactly the files named in <checked>/sums.txt
#   scripts/release.sh apps <folder> <checked>         the same for the apps alone: the folder has no latest.json
#   scripts/release.sh tested <commit>                 refuses unless the full test (full.yml) passed for it, with every job
#   scripts/release.sh open                            refuses when TAG is published, or its image has the version's name already
#   scripts/release.sh draft <folder> <notes>          makes the draft of TAG, in the place of an older draft of it
#   scripts/release.sh fetch <folder>                  downloads the files of TAG, from the draft or the published release
#   scripts/release.sh before <folder>                 the same for the published version before; prints that version
#   scripts/release.sh published <checked>             writes <checked> for a version that is out (for a rehearsal)
#   scripts/release.sh image <checked>                 prints the checked image, NAME@DIGEST
#   scripts/release.sh passed                          prints the run of release.yml for TAG; refuses unless every job passed
#   scripts/release.sh publish <checked>               publishes TAG when draft and image are the checked ones
#   scripts/release.sh look <checked>                  what everybody gets now is what was checked
#
# <checked> is the folder with sums.txt and image.txt, which the run of the tag keeps as its artifact "sums".
# Reads TAG and GITHUB_REPOSITORY, and GH_TOKEN for gh. A draft is seen only with the right "contents: write".
# Tested by scripts/release-test.sh. Needs bash; most steps need gh, publish and look also docker buildx.
set -euo pipefail

refuse() {
  echo "::error::$*" >&2
  exit 1
}
[[ "${TAG:-}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || refuse "TAG is not a version tag such as v0.14.0: '${TAG:-}'"
VERSION="${TAG#v}"
: "${GITHUB_REPOSITORY:?}"
IMAGE="ghcr.io/$(tr '[:upper:]' '[:lower:]' <<<"$GITHUB_REPOSITORY")"
DOWNLOADS="https://github.com/$GITHUB_REPOSITORY/releases"
PAUSE="${REMVANTA_RELEASE_PAUSE:-15}" # seconds between two looks at something GitHub may show a little later

# Every release holds these and nothing else.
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

# versions: the published versions, oldest first.
versions() {
  local answer
  answer="$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases?per_page=100" \
    --jq '.[] | select(.draft == false and .prerelease == false) | .tag_name')" || refuse "GitHub does not say which versions are published"
  sed -nE 's/^v([0-9]+\.[0-9]+\.[0-9]+)$/\1/p' <<<"$answer" | sort -V
}
older() { [ "$1" != "$2" ] && [ "$(printf '%s\n' "$1" "$2" | sort -V | head -1)" = "$1" ]; }

# still_open: asked before anything is built, and again before the kept sums are written over. After publish.yml has begun,
# another build of the same version could never be published, and would stand in the way of the one that was checked.
still_open() {
  local releases named
  releases="$(release_of)" || exit 1
  if grep -q ' published$' <<<"$releases"; then refuse "$TAG is published already. Its files are never replaced: use the next version number."; fi
  named="$(digest_of "$IMAGE:$VERSION")" || exit 1
  [ "$named" = none ] || refuse "publishing $TAG has begun: its image has the name $VERSION. Start publish.yml again, not this run."
  echo "Nothing of $VERSION is published."
}

tested() { # COMMIT
  local runs run jobs
  [[ "$1" =~ ^[0-9a-f]{40}$ ]] || refuse "this is no commit: $1"
  runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/full.yml/runs?head_sha=$1&status=success&per_page=100" --jq '.workflow_runs[].id')" \
    || refuse "GitHub does not say whether the full test passed"
  while read -r run; do
    [[ "$run" =~ ^[0-9]+$ ]] || continue
    # A run can be green with a job that was skipped. A skipped test is no test.
    jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" \
      --jq '"\(.total_count) \([.jobs[] | select(.conclusion == "success")] | length)"')" || refuse "GitHub does not say which jobs of run $run passed"
    if [[ "$jobs" =~ ^[1-9][0-9]*\ [0-9]+$ ]] && [ "${jobs% *}" = "${jobs#* }" ]; then
      echo "The full test passed: run $run."
      return
    fi
  done <<<"$runs"
  refuse "the full test has not passed for $1. Start it (gh workflow run full.yml --ref main), wait for green, then run this again"
}

draft() { # FOLDER NOTES
  local releases id state
  sums "$1" >/dev/null
  [ -s "$2" ] || refuse "there are no notes"
  releases="$(release_of)" || exit 1
  if grep -q ' published$' <<<"$releases"; then refuse "$TAG is published already. Its files are never replaced: use the next version number."; fi
  # Of an earlier try of the same run. Its tag stays.
  while read -r id state; do
    [ -n "$id" ] || continue
    echo "Deleting the $state $id of an earlier try."
    gh api -X DELETE "repos/$GITHUB_REPOSITORY/releases/$id" >/dev/null
  done <<<"$releases"
  gh release create "$TAG" --repo "$GITHUB_REPOSITORY" --draft --verify-tag --title "Remvanta $VERSION" --notes-file "$2" "$1"/*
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

before() { # FOLDER
  local version="" one all
  all="$(versions)" || exit 1
  for one in $all; do if older "$one" "$VERSION"; then version="$one"; fi; done
  [ -n "$version" ] || refuse "there is no published version before $VERSION"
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
  local release digest
  release="$(one_release)" || exit 1
  [[ "$release" == *" published" ]] || refuse "$TAG is not published: only the run of its tag checks a draft"
  digest="$(digest_of "$IMAGE:$VERSION")" || exit 1
  [ "$digest" != none ] || refuse "there is no image $IMAGE:$VERSION"
  mkdir -p "$1"
  echo "$IMAGE@$digest" >"$1/image.txt"
  gh api "repos/$GITHUB_REPOSITORY/releases/${release% *}" --jq '.assets[] | "\(.digest | ltrimstr("sha256:"))  \(.name)"' | LC_ALL=C sort -k2 >"$1/sums.txt"
}

# made_nothing: this attempt ended before it could change the draft or the kept sums. True only when still_open refused it:
# in the first job, or in the job of the draft. Both names are those in release.yml (release-test.sh compares them).
made_nothing() { # RUN ATTEMPT
  local answer
  answer="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$1/attempts/$2/jobs?per_page=100" --jq '
    ([.jobs[] | select(any(.steps[]?; .name == "Nothing of this version is published" and .conclusion == "failure"))] | length > 0)
    and ([.jobs[] | select(.name == "Sign the updates and make the draft")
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
  run="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/release.yml/runs?event=push&branch=$TAG&per_page=100" \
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
  local image digest release newest named folder
  image="$(checked_image "$1")" || exit 1
  digest="${image#*@}"
  release="$(one_release)" || exit 1
  newest="$(versions | tail -1)" || exit 1
  if [ -n "$newest" ] && older "$VERSION" "$newest"; then refuse "$newest is published, which is newer: $VERSION would take its place as the latest one"; fi
  folder="$(mktemp -d)"
  fetch "$folder"
  same "$folder" "$1"
  rm -r "$folder"
  [ "$(digest_of "$image")" = "$digest" ] || refuse "the checked image is not in the registry: $image"
  named="$(digest_of "$IMAGE:$VERSION")" || exit 1
  [ "$named" = none ] || [ "$named" = "$digest" ] || refuse "$IMAGE:$VERSION is another image already: $named"

  # The release names the image of its version, so that comes first. The console in the image offers this version's
  # apps, so it becomes "latest" only when they can be downloaded.
  if [ "$named" = none ]; then name_image "$IMAGE:$VERSION" "$digest"; fi
  if [[ "$release" == *" draft" ]]; then gh release edit "$TAG" --repo "$GITHUB_REPOSITORY" --draft=false --latest; fi
  name_image "$IMAGE:latest" "$digest"
  echo "$VERSION is published."
}

get() { curl -fsSL --retry 3 --max-time 600 -o "$2" "$1"; }

# seen: one look at what everybody gets, without any right.
seen() { # CHECKED FOLDER DIGEST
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
  [ "$(digest_of "$IMAGE:$VERSION")" = "$3" ] && [ "$(digest_of "$IMAGE:latest")" = "$3" ] || { echo "the image's names do not both lead to $3"; return 1; }
}
look() { # CHECKED
  local image folder tries=1
  image="$(checked_image "$1")" || exit 1
  folder="$(mktemp -d)"
  mkdir "$folder/files"
  until seen "$1" "$folder/files" "${image#*@}"; do
    [ "$tries" -lt 8 ] || refuse "what everybody gets now is not what was checked"
    tries=$((tries + 1))
    sleep "$PAUSE" # GitHub's copies of the old version can live a little longer
  done
  rm -r "$folder"
  echo "Everybody gets $VERSION: the files, latest.json for three systems, and the image as $VERSION and latest."
}

step="${1:-}"
case "$step $#" in
  "sums 2" | "same 3" | "tested 2" | "passed 1" | "draft 3" | "fetch 2" | "before 2" | "published 2" | "publish 2" | "look 2") "$@" ;;
  "apps 3") same "$2" "$3" apps ;;
  "open 1") still_open ;;
  "image 2") checked_image "$2" ;;
  *) sed -n 's/^#   //p' "$0" >&2 && exit 64 ;;
esac
