#!/bin/sh
# The Windows system service, end to end. By hand before a release: it needs a Windows PC
# with a desktop, so it is not in CI. Run it on the Mac (or any machine with SSH to both).
#
# What it shows: the installer sets the service up and adds the PC in one step, in the place
# of a computer that was added before (the hand-over the app uses); another
# computer then controls the PC with nobody asked, sends Ctrl+Alt+Del, leaves Windows'
# protected screen again with Escape, and a click on the banner ends the session; a desktop that is closed
# to the system, where no banner can stand, ends one too; clipboard
# text and a file arrive; a browser opens the files of the person signed in, and only what that
# person may open; the same browser through the server alone sees the desktop, clicks, types, passes clipboard
# text, drags Windows' on-screen keyboard over the banner, sees Windows' protected screen and an administrator's
# question (answered with No), has the picture back after a pause, and uses the files; the app can read the service's state; an administrator's switch
# turns nobody-is-here off, and the person signed in is then asked; versions that are broken
# are tried and not installed, a good one is, for the service and for the app; and
# uninstalling removes all of it. It uses the DEVELOPMENT build, an app of its own, unless
# REMVANTA_E2E_RELEASE=1 asks for the release build (only on a PC with no Remvanta of its own).
#
# It does not lock the PC or restart it: the lock screen, the sign-in screen after a
# restart and typing a password are tried by a person. The Ctrl+Alt+Del screen, which it does
# use, is the same protected desktop.
#
# Before it:
#   - the project is copied to both machines (see CLAUDE.md or the README's build notes);
#   - on the Linux machine: the server image, and the test agent (core/build.sh);
#   - on the Windows PC: pwsh apps\desktop\build.ps1 -Configuration Debug -Installer, first with
#     -TestVersion 99.0.0 and then without
#
#   REMVANTA_LINUX_HOST=linux-vm REMVANTA_WINDOWS_HOST=windows-vm REMVANTA_LINUX_ADDRESS=192.168.1.20 \
#       sh scripts/e2e-windows-service.sh remvanta:test
#
# The two hosts are the names SSH knows the machines by. REMVANTA_E2E_PORT is the port the
# test server is published on (18094).
# The values put into the SSH commands are meant to be filled in here, on this side.
# shellcheck disable=SC2029
set -eu

IMAGE=${1:?usage: e2e-windows-service.sh <server image>}
LINUX=${REMVANTA_LINUX_HOST:?give REMVANTA_LINUX_HOST: the SSH name of the Linux machine}
WINDOWS=${REMVANTA_WINDOWS_HOST:?give REMVANTA_WINDOWS_HOST: the SSH name of the Windows PC}
ADDRESS=${REMVANTA_LINUX_ADDRESS:?give REMVANTA_LINUX_ADDRESS: the address of the Linux machine as the Windows PC sees it}
PORT=${REMVANTA_E2E_PORT:-18094}
NAME=remvanta-e2e-winsvc

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
# REMVANTA_E2E_RELEASE=1 tests the release build (build.ps1 -Configuration Release -Installer).
RELEASE=${REMVANTA_E2E_RELEASE:-0}
# REMVANTA_E2E_OLD=<installer on the PC>: the development installer of an OLDER release, for example
# C:\work\Remvanta-old\apps\desktop\build\Remvanta-Dev-0.10.0-x64-Setup.exe. That version is set up, with direct connections
# on, and then takes the version 99.0.0 of this folder: the service and the app beside it. The other steps are left out.
# With REMVANTA_E2E_RELEASE=1 as well it checks the files of a release (CONTRIBUTING.md, "Make a release"): the published installer sets the PC up, then the new one, put into this folder's
# apps\desktop\build, runs over it, and the PC must be reached as the same computer.
OLD=${REMVANTA_E2E_OLD:-}
# Only the versions before 0.11 could be reached by their address.
case "$OLD" in *-0.[0-9].* | *-0.10.*) DIRECT=1 ;; *) DIRECT= ;; esac
windows() { ssh "$WINDOWS" "\$env:REMVANTA_TEST_RELEASE='$RELEASE'; \$env:REMVANTA_TEST_OLD='$OLD'; pwsh -NoProfile -File C:\\work\\Remvanta\\apps\\desktop\\windows\\service-test.ps1 $*"; }

# REMVANTA_E2E_SHOT_NAME=<name>, with REMVANTA_E2E_SHOTS=1: for the picture the PC is added by
# this name in place of the address (one marked line in the PC's hosts file, taken out after).
SHOT_NAME=${REMVANTA_E2E_SHOT_NAME:-}

SCREEN=
KEYBOARD=
# Closed as a person does: Windows starts one that was only stopped again when the desktop comes back.
close_keyboard() {
    ssh "$WINDOWS" 'C:\tools\gui-helper\gui.ps1 -Command {
        (Get-GuiWindow -Title "On-Screen Keyboard" -Timeout 5).GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close()
    }' && KEYBOARD=
}
cleanup() {
    [ -z "$KEYBOARD" ] || close_keyboard || true
    windows remove >/dev/null 2>&1 || true
    [ -z "$SHOT_NAME" ] || windows known >/dev/null 2>&1 || echo "WARNING: the test's line may still be in the Windows PC's hosts file" >&2
    [ -z "$SCREEN" ] || rm -f "$SCREEN"
    ssh "$LINUX" "docker rm -fv $NAME-cut $NAME $NAME-b $NAME-browser >/dev/null 2>&1; docker network rm $NAME >/dev/null 2>&1; rm -rf ~/Remvanta/_vm/winsvc" || true
}
trap cleanup EXIT INT TERM

# A server the Windows PC can reach, an owner whose group lets people in with nobody
# asked, and a second computer (the test agent) that is signed in as that owner.
LINE=$(ssh "$LINUX" "IMAGE='$IMAGE' ADDRESS='$ADDRESS' PORT='$PORT' NAME='$NAME' sh -s" <<'REMOTE'
set -eu
cd ~/Remvanta && export PATH=$HOME/tools/go/bin:$PATH
ROOT=$PWD
. scripts/lib/go.sh
WORK=~/Remvanta/_vm/winsvc
mkdir -p "$WORK"
docker rm -fv "$NAME" "$NAME-b" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true
gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux amd64
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$ADDRESS:$PORT"
echo "$PASSWORD" >"$WORK/password"
docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" -p "$ADDRESS:$PORT:8080" -p "127.0.0.1:$PORT:8080" \
    -p "$ADDRESS:3478:3478/udp" -p "$ADDRESS:3478:3478/tcp" --security-opt no-new-privileges:true \
    --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$ADDRESS" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
# On the machine's own network: a bridged container gets no direct route to the Windows PC.
docker run -d --name "$NAME-b" --network host -v remvanta-linux-target:/target:ro remvanta-linux-build \
    sh -c 'mkdir -p /work && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$NAME-b:/work/testowner"
i=0
until docker exec "$NAME-b" curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || { echo "the server did not start" >&2; exit 1; }
    sleep 0.5
done
owner() { docker exec "$NAME-b" /work/testowner -state /work/owner.json "$@"; }
agent() { docker exec "$NAME-b" /target/debug/remvanta-agent --state /work/controller "$@"; }
owner -server "$URL" -password "$PASSWORD" setup >/dev/null
owner allow view control clipboard files browse >/dev/null
owner unattended on >/dev/null
agent server "$URL" >/dev/null 2>&1
agent enroll "$(owner code)" "Test controller" >/dev/null 2>&1
docker exec -d "$NAME-b" sh -c '/target/debug/remvanta-agent --state /work/controller sign-in > /work/sign-in 2>&1'
sleep 3
owner approve "$(docker exec "$NAME-b" sed -n 's/^OPEN //p' /work/sign-in)" >/dev/null
sleep 2
# A Windows PC that was added before, as the app adds one (the test agent says it is one;
# only a Windows PC may hand over). It hands its place over: the line
# it gets from the server is what the installer is given.
old() { docker exec "$NAME-b" /target/debug/remvanta-agent --state /work/old "$@"; }
old --platform windows join "$URL#$(owner code)" "PC in the study" >"$WORK/old.log" 2>&1 || { grep -v OpenH264 "$WORK/old.log" | tail -3 >&2; exit 1; }
old handover 2>"$WORK/old.log" | grep '^http' || { grep -v OpenH264 "$WORK/old.log" | tail -3 >&2; exit 1; }
REMOTE
)
case $LINE in http*'#'*) pass "a test server at ${LINE%%#*} and a second computer signed in to it" ;; *) fail "no line from the test server" ;; esac

if [ -n "$SHOT_NAME" ]; then
    windows known "'$ADDRESS $SHOT_NAME'" || fail "the name for the picture"
    LINE="http://$SHOT_NAME:$PORT#${LINE#*#}"
fi
windows install "'$LINE'" || fail "the service was not set up"

# The PC took the place of the computer that handed over and has its name. That one stays
# as the app on the PC, to connect to other computers: nobody connects to it.
windows name "'PC in the study'" || fail "the hand-over"
LIST=$(ssh "$LINUX" "docker exec $NAME-b /work/testowner -state /work/owner.json devices")
case "$LIST" in *'PC in the study|pc'*) ;; *) fail "the PC is not listed under its name: $LIST" ;; esac
case "$LIST" in *'PC in the study (app)|app'*) ;; *) fail "the app's own entry is not kept as an app only: $LIST" ;; esac
ssh "$LINUX" "docker exec $NAME-b /work/testowner -state /work/owner.json audit device.replaced" | grep -q . ||
    fail "the server did not record the hand-over"
pass "the service has the PC's name and group, and the app there stays added as an app only"

DEVICE=$(windows device | tr -d '\r\n')
[ -n "$DEVICE" ] || fail "the Windows PC has no device id"

reach() { ssh "$LINUX" "docker exec $NAME-b sh -c 'timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --frames 5 > /work/reach.log 2>&1'"; }
if [ -n "$OLD" ]; then
    reach || fail "the old version cannot be reached"
    [ -z "$DIRECT" ] || windows olddirect || fail "direct connections of the old version"
    if [ "$RELEASE" = 1 ]; then
        windows over || fail "the new installer over the old version"
        reach || fail "the PC cannot be reached after the new installer ran over the old version"
        pass "the new installer took the place of the old version, and the PC is reached as before"
    fi
else
# Ctrl+Alt+Del, a look, Escape, then a click on the banner at the top of the screen. The
# banner ends the session, so the agent must report that the host ended it.
KEYS="ControlLeft+AltLeft+Delete,wait:3000,Escape,wait:1500,click:0.5:0.02,wait:4000"
ENDED=$(ssh "$LINUX" "docker exec $NAME-b sh -c 'timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --keys $KEYS --frames 100000 > /work/session.log 2>&1; grep -o ended_by_host /work/session.log | head -1'" | tr '\n' ' ')
case $ENDED in *ended_by_host*) pass "the second computer controlled the PC with nobody asked, until the banner ended it" ;; *) fail "the session did not go as expected: $ENDED $(ssh "$LINUX" "docker exec $NAME-b sh -c 'grep -v OpenH264 /work/session.log | tail -3'" | cut -c1-400)" ;; esac

windows session || fail "the PC's own log does not show the session"

# A program of the person signed in shows a desktop that is closed to the system. No banner can stand there. The second
# computer connects again at once, while that desktop is still shown.
ssh "$LINUX" "docker exec -d $NAME-b sh -c 'for log in hidden again; do timeout 90 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --frames 100000 > /work/\$log.log 2>&1; done'"
windows shut || fail "a desktop without a banner"
ssh "$LINUX" "docker exec $NAME-b sh -c 'i=0; until grep -q ended_by_host /work/again.log || [ \$i -ge 20 ]; do i=\$((i + 1)); sleep 0.5; done; grep -q ended_by_host /work/hidden.log && grep -q ended_by_host /work/again.log'" ||
    fail "the second computer did not hear that the PC ended both sessions"
# The second session got no new time without a banner. What follows shows that the PC lets people in again.
AGAIN=$(ssh "$LINUX" "docker exec --user 1000 $NAME psql -h /run/remvanta -U remvanta -d remvanta -Atc \"SELECT coalesce(round(extract(epoch FROM ended_at - connected_at) * 1000), 0) FROM sessions ORDER BY created_at DESC LIMIT 1\"")
[ "$AGAIN" -lt 1000 ] || fail "a new session went on for $AGAIN ms on a desktop without a banner"
pass "a new session on such a desktop ends at once ($AGAIN ms)"

# Clipboard text and a file, sent from far with nobody asked.
TEXT="sent by the test $(date +%s)"
FILE="remvanta-test-$(date +%s).txt"
ssh "$LINUX" "docker exec $NAME-b sh -c 'printf %s \"$TEXT\" > /work/clip; echo hello > /work/$FILE; \
    timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --frames 5 --clipboard-file /work/clip --clipboard-send > /work/clip.log 2>&1; \
    timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --frames 5 --files-dir /work/files --send-file /work/$FILE > /work/file.log 2>&1'" ||
    fail "the clipboard or the file was not sent: $(ssh "$LINUX" "docker exec $NAME-b sh -c 'grep -v OpenH264 /work/clip.log | tail -2; grep -v OpenH264 /work/file.log 2>/dev/null | tail -2'" | cut -c1-300)"
windows transfer "'$TEXT'" "$FILE" || fail "the clipboard or the file did not arrive"

# The PC's files from a real browser. Its page is on localhost: a browser needs that or https.
# in_browser [STEPS]: with STEPS through the server alone, and first what windows-in-browser.mjs does.
in_browser() {
    ssh "$LINUX" "NAME='$NAME' PORT='$PORT' STEPS='${1:-}' SHOTS='${REMVANTA_E2E_SHOTS:-}' sh -s" <<'REMOTE'
set -eu
cd ~/Remvanta
WORK=$PWD/_vm/winsvc
cp scripts/lib/files-in-browser.mjs scripts/lib/windows-in-browser.mjs "$WORK/"
docker cp -q "$NAME-b:/work/owner.json" "$WORK/owner.json"
rm -rf "$WORK/go" && mkdir -p "$WORK/go" "$PWD/_vm/shots"
PLAYWRIGHT=$(sed -n 's/.*"@playwright\/test": *"\([^"]*\)".*/\1/p' apps/console/package.json)
docker run --rm --name "$NAME-browser" --network host -v "$WORK":/w:ro -v "$PWD/_vm/shots":/shots -e URL="http://localhost:$PORT" -e OWNER=/w/owner.json \
    -e PASSWORD="$(cat "$WORK/password")" -e PC="PC in the study" -e INTO='C:\Windows' -e STEPS="$STEPS" -e GO=/w/go -e SHOTS="$SHOTS" \
    -e DENIED='C:\Windows\System32\config' "mcr.microsoft.com/playwright:v$PLAYWRIGHT-noble" \
    sh -c "mkdir /t && cd /t && npm init -y >/dev/null && npm install playwright@$PLAYWRIGHT >/dev/null 2>&1 && cp /w/*.mjs . && { timeout 300 node files-in-browser.mjs; ended=\$?; chown -R $(id -u):$(id -g) /shots; exit \$ended; }" 2>&1
REMOTE
}
SEEN=$(in_browser) || fail "the browser could not use the PC's files: $(echo "$SEEN" | tail -4)"
for line in 'back hello from far' 'denied C:\Windows\System32\config' 'denied into C:\Windows'; do
    printf '%s\n' "$SEEN" | grep -qxF "$line" || fail "in the browser: no \"$line\" in: $SEEN"
done
windows browsed "'$(printf '%s\n' "$SEEN" | sed -n 's/^home //p')'" || fail "what the browser left on the PC"

# At Windows' protected screen (here the Ctrl+Alt+Del screen; the lock and sign-in screens
# are the same desktop) the clipboard stays shut: it belongs to the person who is signed in,
# and whoever connects then has not shown that they are that person.
if ssh "$LINUX" "docker exec $NAME-b sh -c 'timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --keys ControlLeft+AltLeft+Delete,wait:3000 --frames 5 --clipboard-file /work/taken --clipboard-fetch > /work/shut.log 2>&1'"; then
    fail "the clipboard was read at the protected screen: $(ssh "$LINUX" "docker exec $NAME-b cat /work/taken" | cut -c1-80)"
fi
SHUT=$(ssh "$LINUX" "docker exec $NAME-b sh -c 'grep -v OpenH264 /work/shut.log | tail -1'" | cut -c1-200)
ssh "$LINUX" "docker exec $NAME-b sh -c 'timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --keys Escape,wait:1500 --frames 5 > /dev/null 2>&1'" || fail "the protected screen was not left"
case $SHUT in *CLIPBOARD*|*clipboard*) pass "the clipboard stays shut at Windows' protected screen" ;; *) fail "the clipboard request at the protected screen ended in another way: $SHUT" ;; esac

# The same PC through the server alone. Where the browser waits for something on the PC, it says "now ...: <word>".
windows window red || fail "the test's window"
SCREEN=$(mktemp)
# cut reset: every connection to the server is closed, and none can be made. "cut open WORD": they can again, and the
# browser hears WORD at that moment.
cut() { ssh "$LINUX" "cd ~/Remvanta/_vm/winsvc && echo $1 >net && until [ \"\$(cat net.now)\" = $1 ]; do sleep 0.05; done && if [ -n '${2:-}' ]; then touch go/${2:-}; fi"; }
ssh "$LINUX" "NAME='$NAME' sh -s" <<'REMOTE' || fail "the line to the server cannot be cut"
set -eu
cd ~/Remvanta
docker build -q -t remvanta-e2e-line -f scripts/lib/line.Dockerfile scripts/lib >/dev/null
echo open >_vm/winsvc/net
docker run -d --name "$NAME-cut" --network "container:$NAME" --cap-add NET_ADMIN --user 0 -v "$PWD/_vm/winsvc":/w -v "$PWD/scripts/lib/cut.sh":/cut.sh:ro \
    remvanta-e2e-line sh /cut.sh /w/net "$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$NAME")" >/dev/null
REMOTE
in_browser ./windows-in-browser.mjs >"$SCREEN" 2>&1 &
BROWSING=$!
# Its answer goes to the browser.
ANSWER=
on_the_pc() {
    ANSWER=
    case $1 in
        # Where Windows' on-screen keyboard is: left, top, right and bottom.
        keyboard | covered)
            KEYBOARD=1
            ANSWER=$(ssh "$WINDOWS" 'C:\tools\gui-helper\gui.ps1 -Command {
                $on = (Get-GuiWindow -Title "On-Screen Keyboard").Current.BoundingRectangle
                "at " + [int]$on.Left + " " + [int]$on.Top + " " + [int]$on.Right + " " + [int]$on.Bottom
            }' |
                tr -d '\r' | sed -n 's/^at //p')
            [ -n "$ANSWER" ] || { echo "Windows' on-screen keyboard is not there"; return 1; }
            ;;
        closed) close_keyboard ;;
        typed) windows typed ;;
        clipboard) windows swap ;;
        protected) windows protected LogonUI ;;
        question) windows protected consent ;;
        refused) windows refused ;;
        pause)
            CAPTURES=$(windows captures | tr -d '\r\n')
            cut reset
            # The PC hears that the line is closed when it sends the next picture, so there has to be one.
            windows window white
            sleep 5 # the PC lets go of its screen after 3 s in which nobody takes a picture
            windows window lime
            sleep 2
            cut open pause
            ;;
        blue)
            NOW=$(windows captures | tr -d '\r\n')
            [ "$NOW" -gt "$CAPTURES" ] || { echo "the capture did not begin again: $CAPTURES times before the pause, $NOW after it"; return 1; }
            windows window blue
            # What both ends told the server about this session.
            WAY=$(ssh "$LINUX" "docker exec --user 1000 $NAME psql -h /run/remvanta -U remvanta -d remvanta -Atc \"SELECT state, host_route, controller_route FROM sessions ORDER BY created_at DESC LIMIT 1\"")
            [ "$WAY" = 'CONNECTED|server|server' ] || { echo "the server knows another way: $WAY"; return 1; }
            ;;
        *) echo "the browser asks for \"$1\""; return 1 ;;
    esac
}
DONE=" "
while kill -0 "$BROWSING" 2>/dev/null; do
    WORD=$(sed -n 's/^now .*: \([a-z]*\)$/\1/p' "$SCREEN" | tail -1)
    case "$DONE" in *" $WORD "*) sleep 0.3; continue ;; esac
    [ -n "$WORD" ] || { sleep 0.3; continue; }
    on_the_pc "$WORD" || fail "at \"$WORD\" through the server: $(tail -3 "$SCREEN")"
    DONE="$DONE$WORD "
    ssh "$LINUX" "cd ~/Remvanta/_vm/winsvc/go && echo '$ANSWER' >new && mv new $WORD"
done
wait "$BROWSING" || fail "the browser through the server: $(tail -12 "$SCREEN")"
SEEN=$(cat "$SCREEN")
windows window close
ssh "$LINUX" "docker rm -fv $NAME-cut >/dev/null"
for line in 'the desktop is seen' 'from the clipboard there: from that PC, ü too' 'the picture goes on in the same session' "the banner stands above Windows' own pages" 'the banner comes back above the on-screen keyboard' 'back hello from far' \
    'denied C:\Windows\System32\config' 'denied into C:\Windows' 'to the end Through the server (443)'; do
    printf '%s\n' "$SEEN" | grep -qxF "$line" || fail "through the server: no \"$line\" in: $SEEN"
done
windows browsed "'$(printf '%s\n' "$SEEN" | sed -n 's/^home //p')'" || fail "what the browser left on the PC, through the server"
pass "through the server alone: desktop, mouse, keys, clipboard, the protected screen, the administrator's question and the files; $(printf '%s\n' "$SEEN" | grep 'after the pause\|40 looks' | paste -sd ';' -)"

# What the app is told, the administrator's switch, and the question a person answers.
windows status on || fail "the service's state"
# The app's window on that PC: what the service says, and no second way to add the PC. It leaves a picture
# in the project's _vm\shots there.
windows shot || fail "the app's window"
windows switch off || fail "the switch"
windows status off || fail "the service's state after the switch"
ssh "$LINUX" "docker exec -d $NAME-b sh -c 'timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --frames 5 > /work/asked.log 2>&1; echo \$? > /work/asked.code'"
# The server goes away and comes back while the question is open, and passes it on again.
windows question || fail "the question"
ssh "$LINUX" "docker restart -t 5 $NAME >/dev/null"
windows again || fail "the question after a reconnect"
windows yes || fail "the question"
# The other computer has to get in after this yes, not only the button be pressed.
CODE=$(ssh "$LINUX" "docker exec $NAME-b sh -c 'i=0; until [ -s /work/asked.code ] || [ \$i -ge 60 ]; do i=\$((i + 1)); sleep 0.5; done; cat /work/asked.code'") || fail "the session a person said yes to did not end"
[ "$CODE" = 0 ] || fail "the yes did not let the session in: $(ssh "$LINUX" "docker exec $NAME-b sh -c 'grep -v OpenH264 /work/asked.log | tail -2'" | cut -c1-300)"
windows asked || fail "the answer"
windows switch on || fail "the switch back"
windows status on || fail "the service's state after the switch back"

fi # not an old version

# New versions, for the service and for the app: broken ones are not installed, a good one is.
# The installer of the test version goes to the Linux machine to be signed with a key made
# for this run, and back.
if [ "$RELEASE" != 1 ]; then
    SETUP=Remvanta-Dev-99.0.0-x64-Setup.exe
    FEED=$(mktemp -d)
    scp -q "$WINDOWS:C:/work/Remvanta/apps/desktop/build/$SETUP" "$FEED/$SETUP" || fail "build the newer version first: build.ps1 -Configuration Debug -Installer -TestVersion 99.0.0"
    scp -q "$FEED/$SETUP" "$LINUX:Remvanta/_vm/winsvc/$SETUP"
    PUBLIC=$(ssh "$LINUX" "SETUP='$SETUP' sh -s" <<'REMOTE'
set -eu
cd ~/Remvanta && export PATH=$HOME/tools/go/bin:$PATH
ROOT=$PWD
. scripts/lib/go.sh
WORK=$ROOT/_vm/winsvc
gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign >&2
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")
"$WORK/updatesign" sign -key "$WORK/test.pem" -public "$PUBLIC" -version 99.0.0 -notes "A test release." -out "$WORK/latest.json" \
    "windows-x86_64,nsis,http://127.0.0.1:18096/$SETUP,$WORK/$SETUP" >&2
echo "$PUBLIC"
REMOTE
    ) || fail "the test version could not be signed"
    scp -q "$LINUX:Remvanta/_vm/winsvc/latest.json" "$FEED/latest.json"
    ssh "$WINDOWS" 'New-Item -ItemType Directory -Force C:\work\Remvanta\_vm\feed | Out-Null'
    scp -q "$FEED/latest.json" "$FEED/$SETUP" "$WINDOWS:C:/work/Remvanta/_vm/feed/"
    rm -rf "$FEED"
    windows updates "'$PUBLIC'" || fail "updates of the service"
    if [ -n "$OLD" ]; then
        [ -z "$DIRECT" ] || windows nodirect || fail "what direct connections left"
        reach || fail "the PC cannot be reached after its service took the new version"
        pass "the service of the old version took the new one, and the PC is reached as before"
    fi
    windows appupdates "'$PUBLIC'" || fail "updates of the app"
fi
windows leave || fail "the PC did not leave its server"
LIST=$(ssh "$LINUX" "docker exec $NAME-b /work/testowner -state /work/owner.json devices")
case "$LIST" in *'PC in the study'*) fail "the PC is still on the server's list: $LIST" ;; esac
pass "a PC that is removed on itself leaves the server's list, with the entry of the app on it"
windows remove || fail "removing it left something"
[ -z "$SHOT_NAME" ] || windows known || fail "the name for the picture is still in the hosts file"
trap - EXIT INT TERM
ssh "$LINUX" "docker rm -fv $NAME $NAME-b >/dev/null; docker network rm $NAME >/dev/null; rm -rf ~/Remvanta/_vm/winsvc"
pass "the test server and the second computer are removed"
echo "all checks passed"
