#!/bin/sh
# End-to-end test of a session that goes through the server alone: the browser and the computer
# know the https address of a reverse proxy and nothing else. No other port of the server can be
# reached, nothing but TCP on 443 reaches the proxy, and the two have no network in common, so
# WebRTC has no way. The proxy's settings are taken word for word from docs/guides/https.md.
#
#   sh scripts/e2e-tunnel.sh remvanta:test [nginx|caddy] [chrome|firefox]
#
# Without a proxy and a browser it runs nginx with Chrome and Caddy with Firefox, side by side.
#
#   web --- proxy:443 --- server:8080        web    the browser (scripts/lib/tunnel-browser.Dockerfile)
#             |                              line   can be slow (scripts/lib/line.py)
#   pc ---- line                             pc     four computers, all the test agent: "Den PC" with a drawn picture
#                                                   and a tone, "Screen PC" with a real X11 screen, "Film PC" with heavy motion,
#                                                   "Desk PC" where a person must accept and nobody does
#
# First everything a session has, a line that is cut, a slow line and a long session
# (e2e/tunnel.spec.ts). Then pc joins the browser's network, and the session moves to WebRTC
# and back, again and again, as that way is cut and mended (e2e/moves.spec.ts). Last the proxy
# reads a changed configuration during a session, on a long way (e2e/reload.spec.ts).
#
# REMVANTA_E2E_LONG=1, before a release: a session of 30 minutes instead of one, and 20 moves
# instead of 3. Then the memory of the computer, the server and the page is held to a limit.
# REMVANTA_E2E_SPECS="tunnel" (or "moves", "reload", or "none") runs one of the three, REMVANTA_E2E_GREP one test.
# REMVANTA_E2E_KEEP=1 leaves everything running. REMVANTA_E2E_TARGET is another volume with the agent.
#
# Linux only, with Docker on this machine. Needs the Linux build of the agent (core/build.sh)
# and Go for the test owner. It publishes no port. Its containers and networks start with
# remvanta-e2e-tunnel and are removed when it ends. The images remvanta-e2e-line and
# remvanta-e2e-browser hold only tools and stay.
set -eu

IMAGE=${1:?give the image to test, for example remvanta:test}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SPECS=${REMVANTA_E2E_SPECS-tunnel moves reload}
# A typing mistake must not look like a test that passed.
case $SPECS in tunnel | moves | reload | "tunnel moves reload" | none) ;; *) echo "REMVANTA_E2E_SPECS is tunnel, moves, reload, \"tunnel moves reload\" or none, not \"$SPECS\"" >&2; exit 64 ;; esac
PLAYWRIGHT=$(sed -n 's/.*"@playwright\/test": *"[^0-9]*\([0-9.]*\)".*/\1/p' "$ROOT/apps/console/package.json")

if [ -z "${2:-}" ]; then
    docker build -q -t remvanta-e2e-line -f "$ROOT/scripts/lib/line.Dockerfile" "$ROOT/scripts/lib" >/dev/null &
    docker build -q -t remvanta-e2e-browser --build-arg PLAYWRIGHT="$PLAYWRIGHT" -f "$ROOT/scripts/lib/tunnel-browser.Dockerfile" "$ROOT/scripts/lib" >/dev/null
    wait $!
    out=$(mktemp)
    sh "$0" "$IMAGE" caddy firefox >"$out" 2>&1 &
    other=$!
    trap 'kill "$other" 2>/dev/null; wait "$other" 2>/dev/null; rm -f "$out"; exit 130' INT TERM
    status=0
    sh "$0" "$IMAGE" nginx chrome || status=$?
    wait "$other" || status=$?
    cat "$out"
    rm -f "$out"
    exit "$status"
fi

BEHIND=$2
BROWSER=${3:-chrome}
case "$BEHIND $BROWSER" in "nginx chrome" | "nginx firefox" | "caddy chrome" | "caddy firefox") ;; *) echo "a proxy is nginx or caddy, a browser chrome or firefox" >&2; exit 64 ;; esac
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-tunnel-$BEHIND-$BROWSER
SERVER=$NAME-server
PROXY=$NAME-proxy
LINE=$NAME-line
FAR=$NAME-far
PC=$NAME-pc
WEB=$NAME-web
GUIDE="$ROOT/docs/guides/https.md"
HOST=remote.example.com # the name in the guide
CADDY=caddy:2.11.9
NGINX=nginx:1.30.9-alpine
AGENT=/target/debug/remvanta-agent
WORK=$(mktemp -d)
WATCHERS=""

remove() {
    docker rm -fv "$NAME-near" "$NAME-cut-web" "$NAME-cut-pc" "$NAME-cut-direct" "$NAME-gate" "$WEB" "$PC" "$LINE" "$FAR" "$PROXY" "$SERVER" >/dev/null 2>&1 || true
    for net in back front pc web; do docker network rm "$NAME-$net" >/dev/null 2>&1 || true; done
}
cleanup() {
    status=$?
    trap - EXIT INT TERM
    if [ "$status" -ne 0 ]; then
        for host in den screen film desk; do
            echo "---- the computer '$host' ($BEHIND, $BROWSER)" >&2
            grep '^remvanta' "$WORK/$host.log" 2>/dev/null | tail -30 | cut -c1-300 >&2 || true
        done
        for box in "$SERVER" "$PROXY" "$LINE" "$FAR" "$NAME-gate" "$NAME-cut-web" "$NAME-cut-pc" "$NAME-cut-direct"; do
            echo "---- $box" >&2
            docker logs "$box" 2>&1 | tail -20 | cut -c1-400 >&2 || true
        done
        echo "---- what both ends told the server last" >&2
        tail -5 "$WORK/routes.log" >&2 2>/dev/null || true
    fi
    if [ -n "${REMVANTA_E2E_KEEP:-}" ]; then
        echo "left running: $NAME-*, its files in $WORK, its watchers$WATCHERS" >&2
        exit "$status"
    fi
    # shellcheck disable=SC2086 # one word for each
    [ -z "$WATCHERS" ] || kill $WATCHERS 2>/dev/null || true
    remove
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
remove

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
# until_ok SECONDS WHAT COMMAND...
until_ok() {
    left=$(($1 * 2)) what=$2
    shift 2
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || fail "$what"
        sleep 0.5
    done
}
address() {
    at=$(docker inspect -f "{{(index .NetworkSettings.Networks \"$NAME-$2\").IPAddress}}" "$1") && [ -n "$at" ] || { echo "$1 has no address in $NAME-$2" >&2; return 1; }
    echo "$at"
}

chmod 755 "$WORK"
mkdir "$WORK/line" "$WORK/disk"
chmod 777 "$WORK/line"
cp -R "$ROOT/apps/console/e2e" "$WORK/e2e"
gobuild "$WORK/testowner" ./cmd/remvanta-testowner
docker build -q -t remvanta-e2e-line -f "$ROOT/scripts/lib/line.Dockerfile" "$ROOT/scripts/lib" >/dev/null
docker build -q -t remvanta-e2e-browser --build-arg PLAYWRIGHT="$PLAYWRIGHT" -f "$ROOT/scripts/lib/tunnel-browser.Dockerfile" "$ROOT/scripts/lib" >/dev/null
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"

# ---- the networks, none of them with a way out, and the server with the two settings of the guide
for net in back front pc web; do docker network create --internal "$NAME-$net" >/dev/null; done
docker run -d --name "$SERVER" --network "$NAME-back" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_ORGANIZATION="Home Lab" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" \
    -e REMVANTA_PUBLIC_URL="https://$HOST" -e REMVANTA_TRUSTED_PROXIES=172.16.0.0/12 "$IMAGE" >/dev/null
AT=$(address "$SERVER" back)

# ---- the proxy
if [ "$BEHIND" = nginx ]; then
    # The certificate is signed by an authority made here, as at home without a public name.
    docker run --rm --user "$(id -u):$(id -g)" -v "$WORK":/work -w /work -e HOST="$HOST" remvanta-linux-build sh -c '
        set -eu
        openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 -subj "/CN=Remvanta test authority" \
            -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign" -keyout authority.key -out proxy-root.crt
        openssl req -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -subj "/CN=$HOST" -keyout proxy.key -out proxy.csr
        printf "subjectAltName=DNS:%s\nextendedKeyUsage=serverAuth\n" "$HOST" > proxy.ext
        openssl x509 -req -in proxy.csr -CA proxy-root.crt -CAkey authority.key -CAcreateserial -days 2 -extfile proxy.ext -out proxy.crt
        chmod 644 proxy.key' >/dev/null 2>&1 || fail "the test certificate could not be made"
    {
        printf 'events {}\nhttp {\n    server {\n        listen 443 ssl;\n        server_name %s;\n' "$HOST"
        printf '        ssl_certificate /work/proxy.crt;\n        ssl_certificate_key /work/proxy.key;\n'
        # shellcheck disable=SC2016 # those are the marks around the example
        sed -n '/^   ```nginx$/,/^   ```$/p' "$GUIDE" | sed '1d;$d'
        printf '    }\n}\n'
    } >"$WORK/nginx.conf"
    grep -q proxy_pass "$WORK/nginx.conf" || fail "the nginx example was not found in $GUIDE"
    set -- -v "$WORK/nginx.conf":/etc/nginx/nginx.conf:ro -v "$WORK":/work:ro "$NGINX"
else
    # An authority of its own instead of Let's Encrypt: that is all that is added.
    {
        printf '{\n\tlocal_certs\n\tskip_install_trust\n}\n'
        sed -n "/^   $HOST {\$/,/^   }\$/p" "$GUIDE"
    } >"$WORK/Caddyfile"
    grep -q reverse_proxy "$WORK/Caddyfile" || fail "the Caddy example was not found in $GUIDE"
    set -- -v "$WORK/Caddyfile":/etc/caddy/Caddyfile:ro "$CADDY"
fi
docker run -d --name "$PROXY" --network "$NAME-back" --sysctl net.ipv4.conf.all.route_localnet=1 "$@" >/dev/null
docker network connect "$NAME-front" "$PROXY"
docker network connect --alias "$HOST" "$NAME-web" "$PROXY"
# The guide has the proxy on the server's machine, where Docker leads 127.0.0.1:8080 to the
# server. The first table does what Docker does there, the second is the router: only TCP on 443.
docker run --rm -i --name "$NAME-gate" --network "container:$PROXY" --cap-add NET_ADMIN remvanta-e2e-line nft -f - <<RULES
table ip published {
    chain out { type nat hook output priority -100; ip daddr 127.0.0.1 tcp dport 8080 dnat to $AT:8080; }
    chain back { type nat hook postrouting priority 100; ip daddr $AT tcp dport 8080 masquerade; }
}
table inet router {
    chain into {
        type filter hook input priority 0; policy drop;
        iifname lo accept
        ct state established,related accept
        tcp dport 443 accept
    }
}
RULES

# ---- the line to the computers, which takes the proxy's place there
echo '{}' >"$WORK/line/pc.json"
chmod 666 "$WORK/line/pc.json"
docker run -d --name "$LINE" --network "$NAME-front" -v "$WORK/line":/line -v "$ROOT/scripts/lib/line.py":/line.py:ro \
    remvanta-e2e-line python3 /line.py 443 "$(address "$PROXY" front):443" /line/pc.json >/dev/null
docker network connect --alias "$HOST" "$NAME-pc" "$LINE"

until_ok 60 "the server did not become ready" curl -fsS "http://$AT:8080/readyz"
owner() { "$WORK/testowner" -state "$WORK/owner.json" "$@"; }
owner -server "http://$AT:8080" -password "$PASSWORD" setup
owner allow view control clipboard files browse audio
until_ok 30 "the proxy did not answer" docker run --rm --network "$NAME-web" remvanta-linux-build curl -fsSk "https://$HOST/readyz"
[ "$BEHIND" = nginx ] || until_ok 10 "the proxy has no authority" docker cp "$PROXY":/data/caddy/pki/authorities/local/root.crt "$WORK/proxy-root.crt"

# ---- the computers, which run as the caller so that what they write can be read from here
docker run -d --name "$PC" --network "$NAME-pc" --user "$(id -u):$(id -g)" -e HOME=/work -e SSL_CERT_FILE=/work/roots.pem -e DISPLAY=:7 \
    --add-host "$HOST:$(address "$LINE" pc)" \
    -v "$WORK":/work -v "${REMVANTA_E2E_TARGET:-remvanta-linux-target}":/target:ro remvanta-linux-build sleep infinity >/dev/null
docker exec "$PC" test -x "$AGENT" || fail "the test agent is missing: run core/build.sh"
docker exec "$PC" sh -c 'cat /etc/ssl/certs/ca-certificates.crt /work/proxy-root.crt >/work/roots.pem'
docker exec -d "$PC" sh -c 'exec Xvfb :7 -screen 0 1280x800x24 -nolisten tcp >/work/xvfb.log 2>&1'
until_ok 15 "the X server did not start" docker exec "$PC" xset q
# A blue screen with an editor on it. It becomes another colour when a test says so.
: >"$WORK/typed.txt"
docker exec "$PC" xsetroot -solid '#3b6ea5'
docker exec -d "$PC" xedit -geometry 900x500+100+100 /work/typed.txt
docker exec -d "$PC" sh -c 'was=; while :; do now=$(cat /work/line/colour 2>/dev/null); [ "$now" = "$was" ] || xsetroot -solid "$now"; was=$now; sleep 0.05; done'

agent() { # state folder, arguments
    state=$1
    shift
    docker exec "$PC" "$AGENT" --state "/work/$state" "$@"
}
for one in "den Den PC" "screen Screen PC" "film Film PC" "desk Desk PC"; do
    state=${one%% *}
    join=$(owner line)
    case $join in "https://$HOST#"*) ;; *) fail "the line to add a computer with does not name https://$HOST" ;; esac
    agent "$state" join "$join" "${one#* }" >"$WORK/$state.log" 2>&1 || fail "'${one#* }' could not be added: $(tail -2 "$WORK/$state.log")"
done
printf 'from the den' >"$WORK/den-clipboard.txt"
head -c 50000000 /dev/urandom >"$WORK/disk/big.bin"
docker exec -d "$PC" sh -c "exec $AGENT --state /work/den host --unattended --test-pattern --audio-tone --files-dir /work/received --input-log /work/den-input.log --clipboard-file /work/den-clipboard.txt >>/work/den.log 2>&1"
docker exec -d "$PC" sh -c "exec $AGENT --state /work/screen host --unattended --system-input --audio-tone --files-dir /work/received --clipboard-file /work/screen-clipboard.txt >>/work/screen.log 2>&1"
docker exec -d "$PC" sh -c "exec $AGENT --state /work/film host --unattended --test-pattern --film --audio-clock >>/work/film.log 2>&1"
docker exec -d "$PC" sh -c "exec $AGENT --state /work/desk host --test-pattern >>/work/desk.log 2>&1"
pass "behind $BEHIND, set up as docs/guides/https.md says, the server gives the https address and four computers are added with it"

# ---- the browser, and a proof that there is no other way
SECRET=$(sed -n 's/.*"secret": *"\([A-Z2-7=]*\)".*/\1/p' "$WORK/owner.json")
[ -n "$SECRET" ] || fail "the test owner's second step was not set up"
cat >"$WORK/env" <<VARS
CI=1
REMVANTA_E2E_URL=https://$HOST
REMVANTA_E2E_PASSWORD=$PASSWORD
REMVANTA_E2E_TOTP=$SECRET
REMVANTA_E2E_WORK=/hosts
REMVANTA_E2E_BROWSER=$BROWSER
REMVANTA_E2E_BEHIND=$BEHIND
REMVANTA_E2E_LONG=${REMVANTA_E2E_LONG:-}
VARS
docker run -d --name "$WEB" --network "$NAME-web" --ipc host --env-file "$WORK/env" -v "$WORK/e2e":/work/e2e:ro \
    -v "$WORK":/hosts:ro -v "$WORK/line":/hosts/line remvanta-e2e-browser \
    sh -c 'pulseaudio --daemonize=yes --exit-idle-time=-1 2>/dev/null; pactl load-module module-null-sink >/dev/null; exec sleep infinity' >/dev/null
until_ok 15 "the browser has no sound server" docker exec "$WEB" pactl info
reaches() { docker exec "$1" timeout 2 bash -c "exec 3<>/dev/tcp/$2/$3" 2>/dev/null; }
# Asks a STUN server for an answer, as WebRTC does it first of all.
stun() { docker exec "$1" timeout 2 bash -c "exec 3<>/dev/udp/$2/3478 && printf '\\0\\1\\0\\0\\x21\\x12\\xa4\\x42remvanta-e2e' >&3 && head -c 2 <&3 | od -An -tx1 | grep -q '01 01'" 2>/dev/null; }
reaches "$WEB" "$HOST" 443 || fail "the browser does not reach the proxy"
reaches "$PC" "$HOST" 443 || fail "the computers do not reach the proxy"
BACK=$(address "$PROXY" back)
LINE_AT=$(address "$LINE" pc)
PROXY_AT=$(address "$PROXY" web)
# The question itself is right, and the server's relay does answer to one who may reach it.
docker run -d --rm --name "$NAME-near" --network "$NAME-back" remvanta-linux-build sleep 60 >/dev/null
until_ok 10 "the server's relay answers nobody by UDP, so this proves nothing" stun "$NAME-near" "$AT"
docker rm -f "$NAME-near" >/dev/null
for box in "$WEB" "$PC"; do
    for to in "$HOST" "$AT" "$BACK"; do
        if stun "$box" "$to"; then fail "$box gets an answer by UDP from $to"; fi
    done
    for to in "$HOST 80" "$HOST 8080" "$HOST 3478" "$AT 8080" "$AT 3478" "$BACK 443"; do
        # shellcheck disable=SC2086 # an address and a port
        if reaches "$box" $to; then fail "$box reaches $to"; fi
    done
done
if reaches "$WEB" "$LINE_AT" 443 || reaches "$PC" "$PROXY_AT" 443; then fail "the browser and the computers have a way to each other"; fi
pass "browser and computers reach port 443 of the proxy, but not its ports 80, 8080 and 3478, nor the server itself, nor each other's network; and nobody there answers WebRTC's first question by UDP"

cutter() { # what, the container whose network it is, network
    echo open >"$WORK/line/$1"
    chmod 666 "$WORK/line/$1"
    docker run -d --name "$NAME-cut-$1" --network "container:$2" --cap-add NET_ADMIN -v "$WORK/line":/line -v "$ROOT/scripts/lib/cut.sh":/cut.sh:ro \
        remvanta-e2e-line sh /cut.sh "/line/$1" "$(address "$2" "$3")" >/dev/null
    until_ok 10 "the network '$1' cannot be cut" test -e "$WORK/line/$1.now"
}
cutter web "$PROXY" web
cutter pc "$PC" pc

# What both ends told the server about the newest session, and how much memory everything has.
docker exec --user 1000 "$SERVER" sh -c 'while sleep 0.25; do psql -h /run/remvanta -U remvanta -d remvanta -Atc \
    "SELECT id, state, host_route, controller_route FROM sessions ORDER BY created_at DESC LIMIT 1"; done' >"$WORK/routes.log" 2>&1 &
WATCHERS="$WATCHERS $!"
(while sleep 5 && [ -d "$WORK" ]; do
    now=$(date +%s)
    for box in "$PC" "$SERVER" "$WEB"; do docker top "$box" -eo pid,rss,args 2>/dev/null | sed "1d;s/^/$now ${box##*-} /"; done
done | awk '{ $3 = ""; print substr($0, 1, 200); fflush() }' >"$WORK/memory.log") 2>/dev/null &
WATCHERS="$WATCHERS $!"

spec() {
    docker exec "$WEB" npx playwright test "e2e/$1.spec.ts" -c e2e/tunnel.config.ts ${REMVANTA_E2E_GREP:+-g "$REMVANTA_E2E_GREP"} || fail "e2e/$1.spec.ts, behind $BEHIND in $BROWSER"
}
case " $SPECS " in *" tunnel "*) spec tunnel ;; esac
# From here on WebRTC has a way: the computers are in the browser's network too. Another one
# for the two would not do: Firefox offers only the address with which it reaches the page's server.
case " $SPECS " in *" moves "* | *" reload "*) docker network connect "$NAME-web" "$PC" ;; esac
case " $SPECS " in *" moves "*)
    cutter direct "$PC" web
    spec moves
    ;;
esac

# Gives the proxy one more site and has it read that, as its owner does it. The file stays the same one: the proxy has it mounted.
reread() { # number of the site
    if [ "$BEHIND" = nginx ]; then
        sed '$d' "$WORK/nginx.conf" >"$WORK/conf"
        printf '    server {\n        listen 443 ssl;\n        server_name other%s.example.com;\n        ssl_certificate /work/proxy.crt;\n        ssl_certificate_key /work/proxy.key;\n    }\n}\n' "$1" >>"$WORK/conf"
        cat "$WORK/conf" >"$WORK/nginx.conf"
        docker exec "$PROXY" nginx -s reload
    else
        printf 'other%s.example.com {\n\trespond "another site"\n}\n' "$1" >>"$WORK/Caddyfile"
        docker exec "$PROXY" caddy reload --config /etc/caddy/Caddyfile
    fi
}
case " $SPECS " in *" reload "*)
    # The browser gets a long way to the proxy too, by a line of its own that takes the proxy's name.
    echo '{"up": 0, "down": 0, "way": 300}' >"$WORK/line/far.json"
    docker run -d --name "$FAR" --network "$NAME-front" -v "$WORK/line":/line -v "$ROOT/scripts/lib/line.py":/line.py:ro \
        remvanta-e2e-line python3 /line.py 443 "$(address "$PROXY" front):443" /line/far.json >/dev/null
    docker network connect "$NAME-web" "$FAR"
    docker exec "$WEB" sh -c "echo '$(address "$FAR" web) $HOST' >>/etc/hosts"
    until_ok 10 "the browser's long way does not work" reaches "$WEB" "$HOST" 443
    : >"$WORK/line/reread"
    chmod 666 "$WORK/line/reread"
    (was=; while sleep 0.1 && [ -d "$WORK" ]; do
        now=$(cat "$WORK/line/reread" 2>/dev/null) || continue
        [ "$now" != "$was" ] || continue
        was=$now
        if reread "$now" >>"$WORK/reread.log" 2>&1; then echo "$now" >"$WORK/line/reread.now"; else tail -3 "$WORK/reread.log" >&2; fi
    done) &
    WATCHERS="$WATCHERS $!"
    spec reload
    ;;
esac
[ "$SPECS" != none ] || { echo "no test was run: REMVANTA_E2E_SPECS=none"; exit 0; }
echo "sessions through the server alone, behind $BEHIND in $BROWSER: passed ($SPECS)"
