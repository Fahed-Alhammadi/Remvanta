#!/usr/bin/env bash
# The steps of a release that have to be right: what is in the draft, whether it may be published, and publishing it.
# The server and the app of each system are released alone (docs/adr/0025 and 0026). TAG says which one it is:
#
#   server-v0.17.0   the server: an image, and a release on GitHub without files
#   v0.17.1-windows  the app for Windows, and so -linux and -mac: its files, and its feed (windows.json), where the installed ones look
#   v0.17.0          the way over: a release with nothing but latest.json, for apps up to 0.16.0, which know no other place.
#                    It is the only one that is marked "latest", and stays it for good.
#
# What must stand at a place that never changes is in the release "updates": the feed of each system, and a copy of its
# download without a number in the name. Installed apps, the web page and the website lead there.
#
# .github/workflows/release-*.yml and publish.yml call this; CONTRIBUTING.md says how a release goes.
#
#   scripts/release.sh tested <commit>          refuses unless the full test of this part passed for it, with every job
#   scripts/release.sh open                     refuses when TAG is published, or its image has the version's name already
#   scripts/release.sh notes                    prints this version's part of CHANGELOG.md
#   scripts/release.sh passed                   prints the run that made TAG; refuses unless every job passed
#   scripts/release.sh publish <checked>        publishes TAG when it is what was checked
#   scripts/release.sh look <checked>           what everybody gets now is what was checked
#
# Only for the server:
#   scripts/release.sh draft <notes>            makes the draft of TAG, in the place of an older draft of it
#   scripts/release.sh before                   prints the published version before
#   scripts/release.sh image <checked>          prints the checked image, NAME@DIGEST
#   scripts/release.sh newest                   prints the newest published app of each system
# Only for an app:
#   scripts/release.sh draft <notes> <folder>   the same, with the files
#   scripts/release.sh before <folder>          the same, and downloads that version's download
#   scripts/release.sh sums <folder>            prints the SHA-256 of each file; refuses when one is missing or too many
#   scripts/release.sh same <folder> <checked>  the folder holds exactly the files named in <checked>/sums.txt
#   scripts/release.sh fetch <folder>           downloads the files of TAG, from the draft or the published release
# Only for the way over (by hand, once, when all three apps are out with this version):
#   scripts/release.sh over <notes>             puts latest.json together from the three feeds and publishes it
#
# <checked> is the folder with image.txt (server) or sums.txt (app), which the run of the tag keeps as its artifact "sums".
# Reads TAG and GITHUB_REPOSITORY, and GH_TOKEN for gh. A draft is seen only with the right "contents: write".
# Tested by scripts/release-test.sh. Needs bash and jq; most steps need gh, those of the server also docker buildx.
set -euo pipefail

refuse() {
  echo "::error::$*" >&2
  exit 1
}
[[ "${TAG:-}" =~ ^(server-v[0-9]+\.[0-9]+\.[0-9]+|v[0-9]+\.[0-9]+\.[0-9]+(-(windows|linux|mac))?)$ ]] \
  || refuse "TAG is not a version tag such as server-v0.17.0, v0.17.1-windows or v0.17.0: '${TAG:-}'"
case "$TAG" in
  server-*) PART=server KIND=server NAMED="server " VERSION="${TAG#server-v}" ;;
  *-*) PART="${TAG##*-}" KIND=app VERSION="${TAG#v}" VERSION="${VERSION%-*}" ;;
  *) PART=over KIND=over VERSION="${TAG#v}" ;;
esac
HEADING="App $VERSION" SYSTEM=""
case "$PART" in
  server) HEADING="Server $VERSION" ;;
  windows) SYSTEM=" for Windows" DOWNLOAD="Remvanta-$VERSION-x64-Setup.exe" FIXED=Remvanta-windows-x64-Setup.exe UPDATE="$DOWNLOAD" TARGET=windows-x86_64 ;;
  linux) SYSTEM=" for Linux" DOWNLOAD="Remvanta-$VERSION-x86_64.AppImage" FIXED=Remvanta-linux-x86_64.AppImage UPDATE="$DOWNLOAD" TARGET=linux-x86_64 ;;
  mac) SYSTEM=" for the Mac" DOWNLOAD="Remvanta-$VERSION-macos-arm64.zip" FIXED=Remvanta-macos-arm64.zip UPDATE="Remvanta-$VERSION-macos-arm64.app.tar.gz" TARGET=darwin-aarch64 ;;
esac
TITLE="Remvanta ${NAMED:-}$VERSION$SYSTEM"
# Up to this version one release was for the server and all three systems.
TOGETHER=0.16.0
: "${GITHUB_REPOSITORY:?}"
IMAGE="ghcr.io/$(tr '[:upper:]' '[:lower:]' <<<"$GITHUB_REPOSITORY")"
DOWNLOADS="https://github.com/$GITHUB_REPOSITORY/releases"
PAUSE="${REMVANTA_RELEASE_PAUSE:-15}" # seconds between two looks at something GitHub may show a little later

# Every release of an app holds these and nothing else. The updater of the Mac takes another file than a person.
names() {
  echo "$DOWNLOAD"
  if [ "$UPDATE" != "$DOWNLOAD" ]; then echo "$UPDATE"; fi
  echo "$PART.json"
}
hash_of() { if command -v sha256sum >/dev/null; then sha256sum <"$1"; else shasum -a 256 <"$1"; fi | cut -d' ' -f1; }

sums() { # FOLDER
  local name there wanted
  wanted="$(names)"
  there="$(cd "$1" && find . -mindepth 1 | sed 's,^\./,,' | LC_ALL=C sort)"
  [ "$there" = "$(LC_ALL=C sort <<<"$wanted")" ] || refuse "these are not the files of a release: $(tr '\n' ' ' <<<"$there")"
  while read -r name; do
    [ -s "$1/$name" ] || refuse "$name is empty"
    echo "$(hash_of "$1/$name")  $name"
  done <<<"$wanted"
}

same() { # FOLDER CHECKED
  local now checked
  now="$(sums "$1")" || exit 1
  [ -s "$2/sums.txt" ] || refuse "there are no checked sums in $2"
  checked="$(tr -d '\r' <"$2/sums.txt")"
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

# versions: the published versions of one part, oldest first. Up to TOGETHER they are the same for all.
versions() { # server|windows|linux|mac
  local answer own one
  answer="$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases?per_page=100" \
    --jq '.[] | select(.draft == false and .prerelease == false) | .tag_name')" || refuse "GitHub does not say which versions are published"
  case "$1" in server) own='^server-v([0-9]+\.[0-9]+\.[0-9]+)$' ;; *) own="^v([0-9]+\.[0-9]+\.[0-9]+)-$1\$" ;; esac
  {
    sed -nE "s/$own/\1/p" <<<"$answer"
    while read -r one; do if [ -n "$one" ] && ! older "$TOGETHER" "$one"; then echo "$one"; fi; done \
      <<<"$(sed -nE 's/^v([0-9]+\.[0-9]+\.[0-9]+)$/\1/p' <<<"$answer")"
  } | sort -V
}
# newest: as the Dockerfile takes it. The server calls the Mac by the name the apps give themselves.
newest() {
  local part version all=""
  for part in windows mac linux; do
    version="$(versions "$part" | tail -1)" || exit 1
    [ -n "$version" ] || refuse "no app is published for $part"
    all="$all ${part/%mac/macos}=$version"
  done
  echo "${all# }"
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
  if [ "$KIND" = server ]; then
    named="$(digest_of "$IMAGE:$VERSION")" || exit 1
    [ "$named" = none ] || refuse "publishing $TAG has begun: its image has the name $VERSION. Start publish.yml again, not this run."
  fi
  echo "Nothing of $VERSION is published."
}

tested() { # COMMIT
  local runs run jobs
  [[ "$1" =~ ^[0-9a-f]{40}$ ]] || refuse "this is no commit: $1"
  runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/full-$PART.yml/runs?head_sha=$1&status=success&per_page=100" --jq '.workflow_runs[].id')" \
    || refuse "GitHub does not say whether the full test ($PART) passed"
  while read -r run; do
    [[ "$run" =~ ^[0-9]+$ ]] || continue
    # A run can be green with a job that was skipped. A skipped test is no test.
    jobs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/jobs?per_page=100" \
      --jq '"\(.total_count) \([.jobs[] | select(.conclusion == "success")] | length)"')" || refuse "GitHub does not say which jobs of run $run passed"
    if [[ "$jobs" =~ ^[1-9][0-9]*\ [0-9]+$ ]] && [ "${jobs% *}" = "${jobs#* }" ]; then
      echo "The full test ($PART) passed: run $run."
      return
    fi
  done <<<"$runs"
  refuse "the full test ($PART) has not passed for $1. Start it (gh workflow run full-$PART.yml --ref main), wait for green, then run this again"
}

draft() { # NOTES [FOLDER]
  local releases id state files=()
  if [ "$KIND" = app ]; then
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
  if [ "$KIND" = server ]; then
    echo "$version"
    return
  fi
  mkdir -p "$1"
  one="$DOWNLOAD" one="${one/$VERSION/$version}"
  gh release download "v$version$(older "$TOGETHER" "$version" && echo "-$PART" || true)" --repo "$GITHUB_REPOSITORY" --dir "$1" --clobber --pattern "$one" >&2
  [ -s "$1/$one" ] || refuse "$version has no $one"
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
  "publish_$KIND" "$1" "${release#* }"
  echo "$TITLE is published."
}
publish_app() { # CHECKED STATE
  local folder
  folder="$(mktemp -d)"
  fetch "$folder"
  same "$folder" "$1"
  feed_names "$folder/$PART.json" "$VERSION" "$TARGET" "$DOWNLOADS/download/$TAG/$UPDATE" || refuse "$PART.json does not name $UPDATE of $TAG"
  if [ "$2" = draft ]; then gh release edit "$TAG" --repo "$GITHUB_REPOSITORY" --draft=false --latest=false; fi
  # From here on people and installed apps get it. The feed comes last: it names a file that must be there.
  fixed_release
  cp "$folder/$DOWNLOAD" "$folder/$FIXED"
  replace "$folder/$FIXED"
  replace "$folder/$PART.json"
  rm -r "$folder"
}
# replace: GitHub takes the old file away before it takes the new one, so a stop in between leaves none. Then again, at once.
replace() { # FILE
  local tries=1
  until gh release upload updates --repo "$GITHUB_REPOSITORY" --clobber "$1"; do
    [ "$tries" -lt 4 ] || refuse "${1##*/} is not in the release \"updates\". Until it is, nobody gets it: start publish.yml again now"
    tries=$((tries + 1))
    sleep "$PAUSE"
  done
}
# feed_names: the feed is of this version and names this one file for this system, with a signature.
feed_names() { # FILE VERSION TARGET URL
  jq -e --arg version "$2" --arg target "$3" --arg url "$4" '
    .version == $version and (.platforms | keys) == [$target] and .platforms[$target].url == $url
    and (.platforms[$target].signature | strings | length > 0)' "$1" >/dev/null
}
fixed_release() {
  local there
  there="$(gh api --paginate "repos/$GITHUB_REPOSITORY/releases?per_page=100" --jq '.[] | select(.tag_name == "updates") | .id')" || refuse "GitHub does not say which releases there are"
  [ -z "$there" ] || return 0
  # Two systems published at the same time may both come here first: then one of them finds it made.
  gh release create updates --repo "$GITHUB_REPOSITORY" --latest=false --title "Always the newest" \
    --notes "The newest app of each system, and the files the installed apps read to update themselves. Never delete this release: every installed app looks here." \
    || gh release view updates --repo "$GITHUB_REPOSITORY" >/dev/null || refuse "the release \"updates\" could not be made"
}
fixed_names() { printf '%s\n' Remvanta-windows-x64-Setup.exe Remvanta-macos-arm64.zip Remvanta-linux-x86_64.AppImage; }
# over: apps up to 0.16.0 read one latest.json with one version, in the release marked "latest". This makes it from the feeds
# of the three systems, which must all be out with exactly this version. Their next step is then their own feed.
over() { # NOTES
  local folder part target file id state releases there
  folder="$(mktemp -d)"
  [ -s "$1" ] || refuse "there are no notes"
  releases="$(release_of)" || exit 1
  if grep -q ' published$' <<<"$releases"; then refuse "$TAG is published already"; fi
  there="$(gh api "repos/$GITHUB_REPOSITORY/releases/tags/updates" --jq '.assets[].name')" || refuse "there is no release \"updates\""
  while read -r file; do
    grep -qxF "$file" <<<"$there" || refuse "the release \"updates\" does not hold $file"
  done < <(fixed_names)
  for part in windows linux mac; do
    case "$part" in
      windows) target=windows-x86_64 file="Remvanta-$VERSION-x64-Setup.exe" ;;
      linux) target=linux-x86_64 file="Remvanta-$VERSION-x86_64.AppImage" ;;
      mac) target=darwin-aarch64 file="Remvanta-$VERSION-macos-arm64.app.tar.gz" ;;
    esac
    get "$DOWNLOADS/download/$TAG-$part/$part.json" "$folder/$part" || refuse "$TAG-$part is not published"
    feed_names "$folder/$part" "$VERSION" "$target" "$DOWNLOADS/download/$TAG-$part/$file" || refuse "the feed of $TAG-$part does not name $file"
    get "$DOWNLOADS/download/$TAG-$part/$file" "$folder/file" || refuse "$file cannot be downloaded"
  done
  mkdir "$folder/out"
  jq -s '.[0] + {platforms: (map(.platforms) | add)}' "$folder/windows" "$folder/linux" "$folder/mac" >"$folder/out/latest.json"
  [ "$(jq '.platforms | length' "$folder/out/latest.json")" = 3 ] || refuse "latest.json does not name three systems"
  # A person who comes here must find the downloads: this release has none, and stays the one GitHub shows first.
  {
    echo "**Download the newest app:** [Windows]($DOWNLOADS/download/updates/Remvanta-windows-x64-Setup.exe) · [Mac, Apple silicon]($DOWNLOADS/download/updates/Remvanta-macos-arm64.zip) · [Linux, AppImage]($DOWNLOADS/download/updates/Remvanta-linux-x86_64.AppImage)"
    echo
    echo "Each system has releases of its own from here on. This one stays marked as the latest, because apps up to $TOGETHER look for their update here."
    echo
    cat "$1"
  } >"$folder/notes"
  # What an earlier try left behind. A draft is nothing anybody sees.
  while read -r id state; do
    [ -z "$id" ] || gh api -X DELETE "repos/$GITHUB_REPOSITORY/releases/$id" >/dev/null
  done <<<"$releases"
  gh release create "$TAG" --repo "$GITHUB_REPOSITORY" --latest --title "$TITLE" --notes-file "$folder/notes" "$folder/out/latest.json"
  get "$DOWNLOADS/latest/download/latest.json" "$folder/seen" && cmp "$folder/seen" "$folder/out/latest.json" || echo "GitHub does not show it yet: look again in a minute."
  rm -r "$folder"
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
seen_app() { # CHECKED FOLDER
  local name
  for name in $(names); do get "$DOWNLOADS/download/$TAG/$name" "$2/$name" || return 1; done
  (same "$2" "$1") || return 1
  # What the installed apps read, and what the web page and the website lead to.
  get "$DOWNLOADS/download/updates/$PART.json" "$2.json" && cmp "$2.json" "$2/$PART.json" || return 1
  get "$DOWNLOADS/download/updates/$FIXED" "$2.file" && cmp "$2.file" "$2/$DOWNLOAD" || return 1
  latest_stays
}
# latest_stays: apps up to 0.16.0 look only there. No later release may take that place.
latest_stays() {
  local file
  file="$(mktemp)"
  get "$DOWNLOADS/latest/download/latest.json" "$file" && [ "$(jq '.platforms | length' "$file")" = 3 ] \
    || { echo "apps up to 0.16.0 find no latest.json for three systems any more"; return 1; }
  rm "$file"
}
seen_server() { # CHECKED FOLDER
  local digest
  digest="$(checked_image "$1")" && digest="${digest#*@}"
  [ "$(digest_of "$IMAGE:$VERSION")" = "$digest" ] && [ "$(digest_of "$IMAGE:latest")" = "$digest" ] || { echo "the image's names do not both lead to $digest"; return 1; }
  latest_stays
}
look() { # CHECKED
  local folder tries=1
  folder="$(mktemp -d)"
  mkdir "$folder/files"
  until "seen_$KIND" "$1" "$folder/files"; do
    [ "$tries" -lt 8 ] || refuse "what everybody gets now is not what was checked"
    tries=$((tries + 1))
    sleep "$PAUSE" # GitHub's copies of the old version can live a little longer
  done
  rm -r "$folder"
  echo "Everybody gets $TITLE."
}

step="${1:-}"
case "$KIND $step $#" in
  "server tested 2" | "server passed 1" | "server publish 2" | "server look 2" | "server notes 1" | "server draft 2" | "server before 1" | "server newest 1") "$@" ;;
  "app tested 2" | "app passed 1" | "app publish 2" | "app look 2" | "app notes 1" | "app draft 3" | "app before 2" | "app sums 2" | "app same 3" | "app fetch 2") "$@" ;;
  "server open 1" | "app open 1") still_open ;;
  "server image 2") checked_image "$2" ;;
  "over over 2" | "over notes 1") "$@" ;;
  *) sed -n 's/^#   //p' "$0" >&2 && exit 64 ;;
esac
