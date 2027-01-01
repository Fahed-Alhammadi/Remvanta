#!/bin/sh
# The system service on a real Linux PC: a small virtual one (KVM) with systemd, a login
# service and a LightDM sign-in screen, started from Debian's own cloud image.
#
#   sh scripts/e2e-linux-pc.sh remvanta:test
#
#   1. The packaged app, run once as an administrator with the server's address, installs
#      the service (a systemd unit) and adds the PC once it is accepted.
#   2. Another computer sees the sign-in screen with nobody asked, and the clipboard stays
#      shut there.
#   3. It types the name and the password from far: the person's desktop appears in the
#      same connection, and the clipboard opens.
#      A browser opens that person's files. The app's window there shows what the service says,
#      offers a repair while the service does not run, and a PC that was removed on the web page
#      asks again.
#   4. The PC is restarted: with nobody signed in, it is back and can be reached again. A browser that
#      goes through the server alone sees the sign-in screen, signs the person in, and has their files.
#   5. The service finds a newer version on a feed made for this run, checks it, puts it in
#      place and starts again as it; the PC is still the same computer.
#   6. Removing the service leaves no unit and no program behind.
#   7. A person does it all in the window: the address, the code, one click for the service with the
#      administrator's question (a rule of the test answers it), the switch with a yes and with a no,
#      and removing the PC. And a service that is installed but was never added does not take the PC
#      off the air.
#
# By hand, before a release: it needs /dev/kvm (x86_64), Docker, Go and openssl, and the
# internet the first time (Debian's cloud image and the desktop's packages; both are kept
# in the volume remvanta-e2e-pc-cache). Builds two development AppImages. Never reads Keys/.
# Starts the containers remvanta-e2e-pc, -b and -vm and the network remvanta-e2e-pc,
# publishes no ports, and removes them afterwards. REMVANTA_E2E_OLD=<development AppImage of an older release> also
# puts this version over that one's service by hand. REMVANTA_E2E_SHOTS=<folder> keeps what
# the other computer saw. REMVANTA_E2E_KEEP=1 leaves the PC running after a failure.
set -eu

IMAGE="${1:?usage: scripts/e2e-linux-pc.sh <image>}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-pc
B=$NAME-b   # the other computer, which runs the test agent
VM=$NAME-vm # the machine the test PC runs in
AGENT=/target/debug/remvanta-agent
STATE=/var/lib/remvanta-dev
STATUS=/run/remvanta-dev/status.json
UNIT=remvanta-dev
PORT=18096
# Changing what the prepared PC holds? Change this name, so it is prepared afresh.
PREPARED=prepared-6.qcow2
CLOUD=https://cloud.debian.org/images/cloud/trixie/latest
WORK=$(mktemp -d)
[ -c /dev/kvm ] || { echo "this test needs /dev/kvm" >&2; exit 1; }

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        echo "---- the service on the PC" >&2
        pc "sudo systemctl status $UNIT --no-pager 2>&1 | head -12; sudo tail -8 $STATE/service/logs/remvanta.log; sudo tail -12 $STATE/logs/remvanta.log; sudo cat $STATUS" 2>/dev/null | cut -c1-300 >&2 || true
        echo "---- its sign-in screen's log" >&2
        pc "sudo grep -i 'authenticat\|session\|user' /var/log/lightdm/lightdm.log | tail -12" 2>/dev/null | cut -c1-200 >&2 || true
        echo "---- the PC's own messages" >&2
        docker exec "$VM" sh -c 'tail -5 /work/serial.log' 2>/dev/null | cut -c1-200 >&2 || true
    fi
    if [ -n "${REMVANTA_E2E_SHOTS:-}" ]; then
        mkdir -p "$REMVANTA_E2E_SHOTS"
        docker cp -q "$B:/work/shots/." "$REMVANTA_E2E_SHOTS/" 2>/dev/null || true
    fi
    rm -rf "${WORK:?}"
    # REMVANTA_E2E_KEEP=1: after a failure the PC and the two containers stay for a look.
    # The next run removes them, or: docker rm -fv <the three names>; docker network rm <name>.
    if [ "$status" -ne 0 ] && [ "${REMVANTA_E2E_KEEP:-0}" = 1 ]; then
        echo "kept for a look: $VM $B $NAME" >&2
        exit "$status"
    fi
    docker rm -fv "$VM" "$B" "$NAME" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$VM" "$B" "$NAME" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
b() { docker exec "$B" "$@"; }
# A command on the test PC, as its user (who may use sudo).
pc() { docker exec "$VM" pc-ssh "$1"; }
within() {
    left=$1
    shift
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || return 1
        sleep 1
    done
}

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/apps/desktop/src-tauri/Cargo.toml" | head -1)
# The newer one is built first, so the program left in the build volume is this version's.
# REMVANTA_E2E_BUILT=1 uses the two that were built before.
if [ "${REMVANTA_E2E_BUILT:-0}" != 1 ]; then
    REMVANTA_TEST_VERSION=99.0.0 sh "$ROOT/apps/desktop/package.sh" debug >"$WORK/package-new.log" 2>&1 || { tail -20 "$WORK/package-new.log" >&2; fail "the newer AppImage was not built"; }
    sh "$ROOT/apps/desktop/package.sh" debug >"$WORK/package.log" 2>&1 || { tail -20 "$WORK/package.log" >&2; fail "the AppImage was not built"; }
fi
OLD="Remvanta-Dev-$VERSION-x86_64.AppImage"
NEW="Remvanta-Dev-99.0.0-x86_64.AppImage"
gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux amd64
gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")
mkdir -p "$WORK/feed"
docker run --rm -v remvanta-desktop-target:/target:ro -v "$WORK":/out remvanta-desktop-build \
    sh -c "cp /target/appimage/$OLD /target/appimage/$NEW /out/feed/ && chown -R $(id -u):$(id -g) /out/feed"
"$WORK/updatesign" sign -key "$WORK/test.pem" -public "$PUBLIC" -version 99.0.0 -notes "A test release." -out "$WORK/feed/latest.json" \
    "linux-x86_64,appimage,http://127.0.0.1:$PORT/$NEW,$WORK/feed/$NEW"
mv "$WORK/feed/$OLD" "$WORK/$OLD"

docker build -q -t remvanta-e2e-pc-vm -f "$ROOT/scripts/lib/pc.Dockerfile" "$ROOT/scripts/lib" >/dev/null
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$NAME:8080"
docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$NAME" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
docker run -d --name "$B" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c 'mkdir -p /work/shots && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$B:/work/testowner"
b test -x "$AGENT" || fail "the test agent is missing: run core/build.sh"
docker run -d --name "$VM" --network "$NAME" --device /dev/kvm -v remvanta-e2e-pc-cache:/cache remvanta-e2e-pc-vm sleep infinity >/dev/null
within 60 b curl -fsS "$URL/readyz" || fail "the server did not become ready"

# The PC's disk: Debian's cloud image, checked against Debian's own list, then started
# once to install a desktop with a sign-in screen. Kept for the next run.
docker exec -e CLOUD="$CLOUD" -e PREPARED="$PREPARED" "$VM" sh -c '
    set -eu
    cd /cache
    [ -f key ] || ssh-keygen -q -t ed25519 -N "" -C "remvanta test PC" -f key
    [ -f "$PREPARED" ] && exit 0
    file=debian-13-generic-amd64.qcow2
    curl -fsSL -A remvanta-test -o base.part "$CLOUD/$file"
    curl -fsSL -A remvanta-test "$CLOUD/SHA512SUMS" | grep " $file\$" | sed "s/ $file\$/ base.part/" | sha512sum -c - >/dev/null
    qemu-img resize -q base.part 12G
    cat > user-data <<DATA
#cloud-config
hostname: den-pc
users:
  - name: tester
    gecos: Tester
    shell: /bin/bash
    sudo: "ALL=(ALL) NOPASSWD:ALL"
    lock_passwd: false
    plain_text_passwd: testpc
    ssh_authorized_keys:
      - $(cat key.pub)
package_update: true
packages: [lightdm, lightdm-gtk-greeter, xserver-xorg, xfce4-session, xfwm4, xfdesktop4, xfce4-panel, xfce4-terminal, dbus-x11, fuse3, xclip, python3, x11-utils, xdotool, pkexec]
runcmd:
  - systemctl set-default graphical.target
power_state:
  mode: poweroff
  condition: true
DATA
    printf "instance-id: remvanta-test-pc\nlocal-hostname: den-pc\n" > meta-data
    cloud-localds seed.iso user-data meta-data
    timeout 1500 qemu-system-x86_64 -enable-kvm -cpu host -smp 4 -m 3072 -display none -vga std -serial file:/cache/prepare.log \
        -drive file=base.part,if=virtio -drive file=seed.iso,format=raw,if=virtio \
        -netdev user,id=n -device virtio-net-pci,netdev=n -device virtio-rng-pci
    grep -q "Cloud-init .* finished" prepare.log
    rm -f prepared-*.qcow2 seed.iso user-data meta-data
    mv base.part "$PREPARED"' || fail "the test PC could not be prepared: $(docker exec "$VM" sh -c 'tail -3 /cache/prepare.log' 2>/dev/null | cut -c1-300)"

# This run's PC is a layer on top of the prepared one, thrown away afterwards.
docker exec "$VM" qemu-img create -q -f qcow2 -b "/cache/$PREPARED" -F qcow2 /work/pc.qcow2
pc_start() { docker exec -d "$VM" sh -c "echo \$\$ > /work/pc.pid; exec qemu-system-x86_64 -enable-kvm -cpu host -smp 4 -m 3072 -display none -vga std -serial file:/work/serial.log \
    -drive file=/work/pc.qcow2,if=virtio -netdev user,id=n,hostfwd=tcp:127.0.0.1:2222-:22 -device virtio-net-pci,netdev=n -device virtio-rng-pci"; }
pc_start
within 180 pc true || fail "the test PC did not start"
# The PC finds the server by the name the other computer uses.
ADDRESS=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$NAME")
pc "echo '$ADDRESS $NAME' | sudo tee -a /etc/hosts >/dev/null"
within 60 pc "pgrep -x lightdm-gtk-gre" || fail "the PC shows no sign-in screen"
docker exec -i "$VM" pc-ssh "cat > Remvanta.AppImage && chmod +x Remvanta.AppImage" <"$WORK/$OLD"

owner() { b /work/testowner -state /work/owner.json "$@"; }
agent() { b "$AGENT" --state /work/controller "$@"; }
owner -server "$URL" -password "$PASSWORD" setup >/dev/null
owner allow view control clipboard files browse >/dev/null
owner unattended on >/dev/null
agent server "$URL" >/dev/null 2>&1
agent enroll "$(owner code)" "Test controller" >/dev/null 2>&1
docker exec -d "$B" sh -c "$AGENT --state /work/controller sign-in > /work/sign-in 2>&1"
sleep 3
owner approve "$(b sed -n 's/^OPEN //p' /work/sign-in)" >/dev/null
sleep 2
# One connection from the other computer. $1 names its log; the rest are the agent's options.
reach() {
    log=$1
    shift
    b sh -c "timeout 120 $AGENT --state /work/controller connect $DEVICE --unattended $* > /work/$log.log 2>&1"
}
said() { b sh -c "grep -v OpenH264 /work/$1.log | tail -2" | cut -c1-300; }
# Whether the picture the other computer got shows the banner: its dark blue, a little
# below the top edge, a third of the way across the banner's width from the middle.
banner_in() {
    docker cp -q "$B:/work/shots/$1" "$WORK/$1"
    # Video does not keep a colour exactly: near enough to #142A50 counts.
    docker run --rm -v "$WORK":/w:ro remvanta-desktop-build sh -c \
        "convert /w/$1 -gravity North -crop 1x1+200+4 -format '%[fx:(abs(u.r-0.078)<0.04&&abs(u.g-0.165)<0.04&&abs(u.b-0.314)<0.06)?1:0]' info:" | grep -q '^1$'
}

# 1. One step as an administrator: install the service and add the PC.
# The PC does not have the sound library: the package brings it.
if pc "/sbin/ldconfig -p | grep -q libasound.so.2"; then fail "the test PC has more than a small system"; fi
# It gets only the server's address, shows a code and waits until the owner accepts it.
# Without https it also wants to hear that the codes are the same.
pc "echo yes | sudo ./Remvanta.AppImage service-setup '$URL' 'PC in the den' 2>&1" >"$WORK/setup.log" &
SETTING_UP=$!
# As a person does: the code has to be on the PC before anybody accepts it. On a slow disk a script is quicker than that.
within 60 grep -q "same code: " "$WORK/setup.log" || fail "the PC shows no code: $(cat "$WORK/setup.log")"
CODE=$(owner accept 'PC in the den') || fail "the owner could not accept the PC: $(cat "$WORK/setup.log")"
wait "$SETTING_UP" || fail "the service was not set up: $(cat "$WORK/setup.log")"
grep -q "same code: $CODE" "$WORK/setup.log" || fail "the PC showed another code than the server ($CODE): $(cat "$WORK/setup.log")"
[ "$(pc "systemctl is-enabled $UNIT; systemctl is-active $UNIT" | tr '\n' ' ')" = "enabled active " ] || fail "the unit is not enabled and running"
within 30 pc "sudo grep -q '\"online\":true' $STATUS" || fail "the service does not say it is connected"
pc "sudo test -x /opt/remvanta-dev-service/AppRun && test \"\$(stat -c '%U %a' $STATE)\" = 'root 700'" || fail "the program or the PC's own folder is not as expected"
DEVICE=$(pc "sudo sed -n 's/.*\"device_id\" *: *\"\\([^\"]*\\)\".*/\\1/p' $STATE/identity.json")
[ -n "$DEVICE" ] || fail "the PC has no device id"
pass "the packaged app, run once as an administrator, installed the service and added the PC"

# 2. The sign-in screen, with nobody signed in.
[ -z "$(pc "loginctl list-sessions --no-legend | grep -v greeter | grep seat0" || true)" ] || fail "somebody is signed in already"
reach greeter --frames 30 --snapshot /work/shots/01-sign-in-screen.png || fail "the sign-in screen could not be seen: $(said greeter)"
b grep -q '"distinct_colours":[0-9][0-9]' /work/greeter.log || fail "the picture of the sign-in screen is blank: $(said greeter)"
banner_in 01-sign-in-screen.png || fail "no banner shows at the sign-in screen while someone is connected"
if reach shut --frames 5 --clipboard-file /work/taken --clipboard-fetch; then fail "the clipboard was read at the sign-in screen"; fi
pass "the other computer sees the PC's sign-in screen with nobody asked, and the clipboard stays shut there"

# 3. Sign in from far: the name, Enter, the password, Enter, in one connection.
reach signin --keys KeyT,KeyE,KeyS,KeyT,KeyE,KeyR,Enter,wait:2500,KeyT,KeyE,KeyS,KeyT,KeyP,KeyC,Enter,wait:25000 --frames 30 --snapshot /work/shots/02-desktop.png ||
    fail "signing in from far did not go through: $(said signin)"
banner_in 02-desktop.png || fail "the banner is gone from the screen once the person is signed in"
within 20 pc "loginctl list-sessions --no-legend | grep tester | grep -q seat0" || fail "nobody is signed in after the password was typed: $(pc 'loginctl list-sessions --no-legend')"
b sh -c 'printf %s "typed far away" > /work/clip'
reach clip --frames 5 --clipboard-file /work/clip --clipboard-send || fail "the clipboard stays shut on the person's own desktop: $(said clip)"
pass "the name and the password typed from far signed the person in, in the same connection, and the clipboard opened"

# 3b. Its files from a browser, with the rights of the person who is signed in and nothing more.
docker cp -q "$ROOT/scripts/lib/files-in-browser.mjs" "$B:/work/files-in-browser.mjs"
docker cp -q "$B:/work/owner.json" "$WORK/owner.json"
cp "$ROOT/scripts/lib/files-in-browser.mjs" "$WORK/files-in-browser.mjs"
PLAYWRIGHT=$(sed -n 's/.*"@playwright\/test": *"\([^"]*\)".*/\1/p' "$ROOT/apps/console/package.json")
# In the server's own network, so that the page is on localhost: a browser needs that or https.
in_browser() { # name and password for the sign-in screen, if it is to sign in there
    docker run --rm --name "$NAME-browser" --network "container:$NAME" -v "$WORK":/w:ro -e SIGN_IN="${1:-}" -e URL=http://localhost:8080 -e OWNER=/w/owner.json \
        -e PASSWORD="$PASSWORD" -e PC="PC in the den" -e DENIED="/root|/var/lib/remvanta-dev" -e INTO=/etc "mcr.microsoft.com/playwright:v$PLAYWRIGHT-noble" \
        sh -c "mkdir /t && cd /t && npm init -y >/dev/null && npm install playwright@$PLAYWRIGHT >/dev/null 2>&1 && cp /w/files-in-browser.mjs . && timeout 240 node files-in-browser.mjs" 2>&1
}
SEEN=$(in_browser) || fail "the browser could not use the PC's files: $(echo "$SEEN" | tail -4)"
for line in "home /home/tester" "back hello from far" "denied /root" "denied /var/lib/remvanta-dev" "denied into /etc"; do
    echo "$SEEN" | grep -qxF "$line" || fail "in the browser: no \"$line\" in: $SEEN"
done
# The home folder is private, so the file is too.
[ "$(pc "stat -c '%U %a' /home/tester/from-browser.txt")" = "tester 600" ] || fail "the sent file is not the person's own: $(pc "ls -la /home/tester")"
within 10 pc "! pgrep -f '[f]iles-worker'" || fail "a worker for files stays after the session"
pass "a browser opens the files of the person signed in, sends one, and gets nowhere that person may not go"

# 3c. The app's window on that PC, as the person signed in there sees it: it shows what the service
# says, offers no second way to add the PC, and says so when the service does not run.
on_page() { pc "grep -qF '$1' /tmp/page.txt"; }
DESK="export DISPLAY=:0 XAUTHORITY=/home/tester/.Xauthority XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus"
app_start() {
    pc "rm -f /tmp/page.txt"
    docker exec -d "$VM" pc-ssh "$DESK WEBKIT_DISABLE_COMPOSITING_MODE=1 REMVANTA_WINDOW_DUMP=/tmp/page.txt; exec ./Remvanta.AppImage >/tmp/app.log 2>&1"
}
app_stop() {
    pc "pkill -u tester -x 'remvanta|AppRun.wrapped'" || true
    sleep 2
}
app_start
within 60 on_page "PC in the den is connected to $NAME" || fail "the window does not show the PC the service shares: $(pc 'cat /tmp/page.txt; tail -3 /tmp/app.log' | head -20)"
pc "grep -qx Yes /tmp/page.txt" || fail "the window does not say that the PC works after a restart: $(pc 'cat /tmp/page.txt' | head -20)"
if on_page 'control "Connect"'; then fail "the window asks for a server although the service shares the PC"; fi
if on_page 'control "Set up the service"'; then fail "the window offers a service that is there"; fi
reach window --frames 30 --snapshot /work/shots/04-window.png || fail "the PC cannot be reached while its window is open: $(said window)"
pc "sudo systemctl stop $UNIT"
within 30 on_page 'control "Repair the service"' || fail "the window does not notice that the service stopped: $(pc 'cat /tmp/page.txt' | head -20)"
if on_page "is connected to"; then fail "the window says connected although the service does not run"; fi
pc "sudo systemctl start $UNIT"
within 60 on_page "PC in the den is connected to $NAME" || fail "the window does not notice that the service is back"
pass "the app's window shows what the service says, and offers the repair while the service does not run"

# Removed on the web page: the PC notices, and asks again without forgetting itself first.
owner revoke "$DEVICE" >/dev/null || fail "the owner could not remove the PC"
within 60 on_page 'control "Add this computer again"' || fail "the window does not say that the PC was removed: $(pc 'cat /tmp/page.txt' | head -20)"
pc "echo yes | sudo /opt/remvanta-dev-service/AppRun service-join '$URL' 'PC in the den' 2>&1" >"$WORK/again.log" &
owner accept 'PC in the den' >/dev/null || fail "the removed PC did not ask again: $(cat "$WORK/again.log")"
wait $! || fail "the removed PC was not added again: $(cat "$WORK/again.log")"
WAS=$DEVICE
DEVICE=$(pc "sudo sed -n 's/.*\"device_id\" *: *\"\\([^\"]*\\)\".*/\\1/p' $STATE/identity.json")
[ -n "$DEVICE" ] && [ "$DEVICE" != "$WAS" ] || fail "the PC has no new id after it was added again"
within 60 on_page "PC in the den is connected to $NAME" || fail "the window does not show the PC that was added again"
reach again --frames 10 || fail "the PC cannot be reached after it was added again: $(said again)"
app_stop
pass "a PC that was removed on the web page says so, asks again and is reached again"

# 4. A restart. Nobody signs in; the PC must be back by itself.
pc "sudo systemctl reboot" || true
sleep 15
within 180 pc true || fail "the PC did not come back from its restart"
within 90 pc "sudo grep -q '\"online\":true' $STATUS" || fail "after the restart the service is not connected"
[ -z "$(pc "loginctl list-sessions --no-legend | grep -v greeter | grep seat0" || true)" ] || fail "somebody is signed in after the restart"
reach restarted --frames 30 --snapshot /work/shots/03-after-restart.png || fail "the PC cannot be reached after its restart: $(said restarted)"
banner_in 03-after-restart.png || fail "no banner shows after the restart"
SEEN=$(in_browser) || fail "the browser could not connect after the restart: $(echo "$SEEN" | tail -4)"
[ "$(echo "$SEEN" | head -1)" = shut ] || fail "files are open at the sign-in screen: $SEEN"
pass "at the sign-in screen there are no files"
pc "rm -f /home/tester/from-browser.txt"
sleep 30 # the server takes each code of the owner once, and the browser before used the one of now
SEEN=$(in_browser tester:testpc) || fail "the browser could not sign in through the server: $(echo "$SEEN" | tail -6)"
for line in "sign-in screen Through the server (443)" "desktop in the same session" "home /home/tester" "back hello from far" "denied /root" "denied into /etc" "to the end Through the server (443)"; do
    echo "$SEEN" | grep -qxF "$line" || fail "through the server: no \"$line\" in: $SEEN"
done
at_seat() { pc "loginctl list-sessions --no-legend | grep tester | grep seat0"; }
at_seat >/dev/null || fail "nobody is signed in after the browser typed the password: $(pc 'loginctl list-sessions --no-legend')"
# Signed out again: what follows needs the sign-in screen.
pc "sudo loginctl terminate-session $(at_seat | awk '{ print $1 }')"
within 60 pc "pgrep -x lightdm-gtk-gre" || fail "the sign-in screen did not come back"
pass "through the server alone, a browser sees the sign-in screen, signs the person in and has their files, in one session"
pass "after a restart, with nobody signed in, the PC is back and can be reached"

# 5. An update, from a feed on the PC itself that a key made for this run signed.
docker exec "$VM" pc-ssh "mkdir -p feed" && for file in latest.json "$NEW"; do
    docker exec -i "$VM" pc-ssh "cat > feed/$file" <"$WORK/feed/$file"
done
feed_start() {
    docker exec -d "$VM" pc-ssh "cd feed && exec python3 -m http.server $PORT --bind 127.0.0.1 >/dev/null 2>&1"
    within 20 pc "curl -fsS -o /dev/null http://127.0.0.1:$PORT/latest.json || python3 -c 'import urllib.request; urllib.request.urlopen(\"http://127.0.0.1:$PORT/latest.json\")'" || fail "the feed on the PC does not answer"
}
feed_start
# First versions that are broken on purpose. None of them gets in, and the PC stays the
# computer it was, reached as before.
# How the version that is tried behaves (hooks.rs), and how patient the one that tries is.
trial() { pc "sudo rm -f $STATE/service/trial.json; printf '%s\\n' 'reach 15' 'steady 5' $* | sudo tee $STATE/service/trial-test >/dev/null; sudo systemctl restart $UNIT"; }
saved() { pc "sudo sha256sum $STATE/identity.json $STATE/device.key"; }
LOG=$STATE/service/logs/remvanta.log
BEFORE=$(saved)
pc "echo '{\"feed\":\"http://127.0.0.1:$PORT/latest.json\",\"public_key\":\"$PUBLIC\"}' | sudo tee $STATE/service/update-test.json >/dev/null "
for broken in "'break exit'" "'break helper' 'start 20'" "'break offline'"; do
    pc "sudo truncate -s 0 $LOG"
    trial "$broken"
    within 150 pc "sudo grep -q '99.0.0 does not work on this computer and is not installed' $LOG" || fail "a broken version ($broken) was not found to be broken: $(pc "sudo tail -4 $LOG" | cut -c1-300)"
    within 40 pc "sudo grep -q '\"online\":true' $STATUS && sudo grep -q '\"version\":\"$VERSION\"' $STATUS" || fail "after a broken version ($broken) the PC is not connected as before"
    [ "$(saved)" = "$BEFORE" ] || fail "the trial of a broken version ($broken) changed the PC's identity"
    within 20 pc "sudo test ! -e $STATE/service/trial && test ! -e /opt/remvanta-dev-service.new && ! pgrep -f '[s]ervice-trial|[h]elper --trial'" || fail "the trial of a broken version ($broken) left something behind"
done
reach survived --frames 10 || fail "the PC cannot be reached after three broken versions: $(said survived)"
pass "versions that end at once, have no working helper or do not connect are not installed; the PC is reached as before"

# The power goes out in the middle of a trial.
trial "'break hang' 'start 170'"
within 60 pc "sudo test -e $STATE/service/trial/run && pgrep -f '[s]ervice-trial'" || fail "no trial began"
docker exec "$VM" sh -c 'kill -9 "$(cat /work/pc.pid)"'
sleep 2
pc_start
within 180 pc true || fail "the PC did not start again after the power cut"
within 90 pc "sudo grep -q '\"online\":true' $STATUS && sudo grep -q '\"version\":\"$VERSION\"' $STATUS" || fail "after a power cut during a trial the PC is not back as it was"
[ "$(saved)" = "$BEFORE" ] || fail "the power cut changed the PC's identity"
pc "sudo test ! -e $STATE/service/trial && sudo grep -q '\"tries\":1' $STATE/service/trial.json" || fail "the trial that was cut off was not cleaned up and counted"
pass "a power cut in the middle of a trial leaves the PC with the version it had"

feed_start
# With a text terminal in front no helper runs, so a new version could not show that its own does.
SCREEN_VT=$(pc "sed s/tty// /sys/class/tty/tty0/active")
# 0x5606 is VT_ACTIVATE: this small system has no chvt.
terminal() { pc "sudo python3 -c 'import fcntl; fcntl.ioctl(open(\"/dev/tty0\", \"w\"), 0x5606, $1)'" || fail "terminal $1 could not be brought to the front"; }
terminal 5
sleep 3
pc "sudo truncate -s 0 $LOG"
trial ""
sleep 30
if pc "sudo grep -q 'trying version' $LOG"; then fail "a version was tried with no screen on which its helper could run"; fi
terminal "$SCREEN_VT"
within 180 pc "sudo grep -q '\"version\":\"99.0.0\"' $STATUS && sudo grep -q '\"online\":true' $STATUS" ||
    fail "the service did not become the new version: $(pc "sudo tail -3 $STATE/service/logs/remvanta.log" | cut -c1-300)"
[ "$(pc "sudo cat $STATE/service/updated-to")" = 99.0.0 ] || fail "the service did not note the version it took"
[ "$(pc "sudo sed -n 's/.*\"device_id\" *: *\"\\([^\"]*\\)\".*/\\1/p' $STATE/identity.json")" = "$DEVICE" ] || fail "the PC is another computer after the update"
reach updated --frames 10 || fail "the PC cannot be reached after its update: $(said updated)"
pc "sudo test ! -e $STATE/service/trial.json && test ! -e /opt/remvanta-dev-service.old && test ! -e /opt/remvanta-dev-service.new" || fail "the update left something behind"
pass "with a text terminal in front the new version waited for the screen"
pass "the service found version 99.0.0, checked it, tried it, put it in place and started again as it; the PC is still the same computer"

# Somebody signs in once more, for the steps in the window (7): the PC was started again since.
reach signin2 --keys KeyT,KeyE,KeyS,KeyT,KeyE,KeyR,Enter,wait:2500,KeyT,KeyE,KeyS,KeyT,KeyP,KeyC,Enter,wait:20000 --frames 5 || fail "signing in from far did not go through: $(said signin2)"

# 6. Removing it.
REMOVED=$(pc "sudo /opt/remvanta-dev-service/AppRun service-uninstall 2>&1") || fail "the service was not removed: $REMOVED"
pc "! test -e /etc/systemd/system/$UNIT.service && ! test -e /opt/remvanta-dev-service && ! pgrep -f 'remvanta (service|helper)' >/dev/null" ||
    fail "removing the service left something: $(pc "ls /etc/systemd/system/$UNIT.service /opt 2>&1; pgrep -af remvanta" | tr '\n' ' ')"
pass "removing the service leaves no unit, no program and no process"

# An older release's service, and this version put over it by hand, as the changelog tells a person whose line is too slow for the old one.
if [ -n "${REMVANTA_E2E_OLD:-}" ]; then
    pc "sudo rm -f $STATE/service/update-test.json $STATE/service/trial-test"
    docker exec -i "$VM" pc-ssh "cat > old.AppImage && chmod +x old.AppImage" <"$REMVANTA_E2E_OLD"
    pc "sudo ./old.AppImage service-setup 2>&1" >"$WORK/old.log" || fail "the older service could not be set up: $(tail -3 "$WORK/old.log")"
    within 90 pc "sudo grep -q '\"online\":true' $STATUS && ! sudo grep -q '\"version\":\"$VERSION\"' $STATUS" || fail "the older service is not connected: $(pc "sudo cat $STATUS" | cut -c1-300)"
    echo "    the older service: $(pc "sudo sed -n 's/.*\"version\":\"\([^\"]*\)\".*/\1/p' $STATUS")"
    pc "sudo ./Remvanta.AppImage service-setup 2>&1" >"$WORK/over.log" || fail "this version could not be put over the older one: $(tail -3 "$WORK/over.log")"
    within 90 pc "sudo grep -q '\"online\":true' $STATUS && sudo grep -q '\"version\":\"$VERSION\"' $STATUS" || fail "this version did not take the older one's place: $(pc "sudo cat $STATUS" | cut -c1-300)"
    [ "$(pc "sudo sed -n 's/.*\"device_id\" *: *\"\\([^\"]*\\)\".*/\\1/p' $STATE/identity.json")" = "$DEVICE" ] || fail "put over by hand, the PC is another computer"
    reach byhand --frames 10 || fail "the PC cannot be reached after it was updated by hand: $(said byhand)"
    pc "sudo /opt/remvanta-dev-service/AppRun service-uninstall 2>&1" >/dev/null || fail "the service was not removed again"
    pass "service-setup from this version's package replaces an older service; the PC stays the same computer"
fi

# 7. A person does it in the window.
signed_in() { pc "loginctl list-sessions --no-legend | grep tester | grep -q seat0"; }
signed_in || fail "nobody is signed in at the PC any more"
press() { # the name of a control
    within 20 on_page "control \"$1\"" || fail "the window has no \"$1\": $(pc 'cat /tmp/page.txt' | head -20)"
    pc "$DESK; set -- \$(sed -n 's/^control \"$1\" \([0-9]*\) \([0-9]*\)\$/\1 \2/p' /tmp/page.txt | head -1); id=\$(xdotool search --onlyvisible --name '^Remvanta Dev\$' | tail -1)
        xdotool windowactivate --sync \$id mousemove --window \$id \$1 \$2 click 1"
}
# Who may be an administrator: the test's rule answers the system's question.
administrator() { # YES or NO
    pc "echo 'polkit.addRule(function(action, subject) { if (action.id == \"org.freedesktop.policykit.exec\") return polkit.Result.$1; });' | sudo tee /etc/polkit-1/rules.d/49-test.rules >/dev/null; sudo systemctl restart polkit"
    sleep 1
}
the_id() { pc "sudo sed -n 's/.*\"device_id\" *: *\"\\([^\"]*\\)\".*/\\1/p' '$1'"; }
page_now() { pc "grep -v '^control' /tmp/page.txt" | tr '\n' ' ' | cut -c1-400; }
owner revoke "$DEVICE" >/dev/null
pc "sudo rm -rf $STATE; rm -rf /home/tester/.local/share/Remvanta*"
MINE="/home/tester/.local/share/Remvanta/Remvanta Dev/identity.json"
administrator YES
app_start
within 60 on_page 'control "Connect"' || fail "the first page did not appear: $(page_now)"
pc "$DESK; id=\$(xdotool search --onlyvisible --name '^Remvanta Dev\$' | tail -1); xdotool windowactivate --sync \$id mousemove --window \$id 280 223 click 1 type --delay 20 '$URL'"
press "Connect"
CODE=$(owner accept) || fail "the app did not ask: $(page_now)"
within 20 on_page "Did you accept" || fail "without https the app does not ask again: $(page_now)"
on_page "$CODE" || fail "the app shows another code than the server ($CODE): $(page_now)"
press "Yes, the same code"
within 30 on_page "is connected to" || fail "the PC was not added: $(page_now)"
DEVICE=$(the_id "$MINE")
reach byapp --frames 5 || fail "the PC the app added cannot be reached: $(said byapp)"
pass "a person added the PC in the window"

# A service that is there but on no server: the app goes on sharing, also after its next start.
app_stop
pc "sudo ./Remvanta.AppImage service-setup 2>&1" >/dev/null || fail "the service could not be installed alone"
app_start
within 60 on_page "is connected to" || fail "a service that was never added took the PC off the air: $(page_now)"
within 30 on_page 'control "Finish setting up the service"' || fail "the window does not offer to finish the service: $(page_now)"
reach alone --frames 5 || fail "a service that was never added took the PC off the air: $(said alone)"
pass "a service that is installed but never added does not take the PC off the air"

administrator NO
press "Finish setting up the service"
within 30 on_page "administrator" || fail "a refused question is not told: $(page_now)"
sleep 3
reach refused --frames 5 || fail "after a refused question the PC cannot be reached: $(said refused)"
administrator YES
press "Finish setting up the service"
within 60 pc "grep -qx Yes /tmp/page.txt" || fail "the service did not take the PC over: $(page_now)"
DEVICE=$(the_id "$STATE/identity.json")
reach byservice --frames 5 || fail "the PC the service took over cannot be reached: $(said byservice)"
[ "$(owner devices | grep -c '|pc$')" = 2 ] || fail "the PC is not on the list once: $(owner devices | tr '\n' ' ')"
pass "with the administrator's no nothing changes; with a yes the service takes the PC over, and it is on the list once"

press "Allow access to this computer"
within 20 pc "sudo grep -q '\"unattended\":false' $STATUS" || fail "the switch did not turn access off"
administrator NO
sleep 2
press "Allow access to this computer"
within 20 on_page "Nothing was changed" || fail "the refused switch is not told: $(page_now)"
pc "sudo grep -q '\"unattended\":false' $STATUS" || fail "a refused question changed the switch"
administrator YES
press "Allow access to this computer"
within 20 pc "sudo grep -q '\"unattended\":true' $STATUS" || fail "the switch did not turn access on"
pass "the switch asks an administrator each time, and a no changes nothing"

# Uninstalled behind the app's back: its own entry cannot be connected to any more, so it says so, and the
# repair brings the same PC back.
pc "sudo /opt/remvanta-dev-service/AppRun service-uninstall" >/dev/null 2>&1 || fail "the service was not removed"
within 40 on_page 'control "Repair the service"' || fail "the window does not notice that the service is gone: $(page_now)"
press "Repair the service"
within 90 pc "grep -qx Yes /tmp/page.txt" || fail "the repair did not bring the service back: $(page_now)"
[ "$(the_id "$STATE/identity.json")" = "$DEVICE" ] || fail "the repaired PC is another computer"
reach repaired --frames 5 || fail "the repaired PC cannot be reached: $(said repaired)"
pass "a service that was uninstalled is noticed, and the repair brings the same PC back"

press "Settings"
press "Remove this computer"
press "Remove"
within 40 on_page 'control "Connect"' || fail "after removing the PC the window does not ask for a server: $(page_now)"
pc "sudo grep -q '\"enrolled\":false' $STATUS" || fail "the service still has its server"
# Only the computer that controls is left.
if [ "$(owner devices | grep -c '|pc$')" != 1 ]; then fail "the PC is still on the server's list: $(owner devices | tr '\n' ' ')"; fi
pass "the PC is removed from its server in the window, also with the service"

echo "all checks passed"
