#!/bin/sh
# Runs the four parts of Remvanta as one unit, as PUID:PGID: PostgreSQL (reachable only
# through a private socket), the coturn relay, guacd (RDP and VNC, reachable only from
# inside the container) and the server. If any of them stops, the
# container stops, so Docker's restart policy brings all of them back together.
set -eu
umask 077

DATA_DIR="${REMVANTA_DATA_DIR:-/data}"
RUN_DIR="${REMVANTA_RUN_DIR:-/run/remvanta}"
DB_DIR="$DATA_DIR/db"
SECRETS_DIR="$DATA_DIR/secrets"
RELAY_MIN="${REMVANTA_RELAY_MIN_PORT:-49160}"
RELAY_MAX="${REMVANTA_RELAY_MAX_PORT:-49179}"

# The owner's credentials are for the server only. Keep them out of the other processes.
admin_username="${REMVANTA_ADMIN_USERNAME:-}"
admin_password="${REMVANTA_ADMIN_PASSWORD:-}"
unset REMVANTA_ADMIN_USERNAME REMVANTA_ADMIN_PASSWORD

if ! mkdir -p "$DB_DIR" "$SECRETS_DIR" 2>/dev/null || ! [ -w "$DATA_DIR" ]; then
    echo "remvanta: cannot write to $DATA_DIR as user $(id -u):$(id -g). Check the volume's owner, or PUID and PGID." >&2
    exit 1
fi
# Leftovers of a container that was killed: a stale socket or pid file.
find "${RUN_DIR:?}" -mindepth 1 -maxdepth 1 \( -name '.s.PGSQL.*' -o -name '*.pid' \) -delete

# ---- PostgreSQL
if [ ! -s "$DB_DIR/PG_VERSION" ]; then
    echo "remvanta: creating the database"
    # Access control is the socket: it is in a folder only this user can enter, and
    # PostgreSQL does not listen on the network at all.
    initdb -D "$DB_DIR" -U remvanta --auth=trust --encoding=UTF8 --locale=C.UTF-8 >/dev/null
fi
have=$(cat "$DB_DIR/PG_VERSION")
if [ "$have" != "17" ]; then
    echo "remvanta: the database in $DB_DIR is PostgreSQL $have, but this image runs PostgreSQL 17. See the README, 'Updating'." >&2
    exit 1
fi
postgres -D "$DB_DIR" -c listen_addresses='' -c unix_socket_directories="$RUN_DIR" -c unix_socket_permissions=0700 \
    -c jit=off -c logging_collector=off -c log_min_messages=warning &
pg_pid=$!
app_pid=""
turn_pid=""
guacd_pid=""

stop_all() {
    trap '' TERM INT
    if [ -n "$app_pid" ]; then
        kill -TERM "$app_pid" 2>/dev/null || true
        wait "$app_pid" 2>/dev/null || true
    fi
    if [ -n "$turn_pid" ]; then
        kill -TERM "$turn_pid" 2>/dev/null || true
    fi
    if [ -n "$guacd_pid" ]; then
        kill -TERM "$guacd_pid" 2>/dev/null || true
    fi
    # INT is PostgreSQL's "fast" shutdown: disconnect clients and write everything to disk.
    kill -INT "$pg_pid" 2>/dev/null || true
    wait "$pg_pid" 2>/dev/null || true
}
trap 'stop_all; exit 0' TERM INT

i=0
until pg_isready -q -h "$RUN_DIR" -U remvanta -d postgres; do
    i=$((i + 1))
    if [ "$i" -gt 120 ] || ! kill -0 "$pg_pid" 2>/dev/null; then
        echo "remvanta: the database did not start" >&2
        stop_all
        exit 1
    fi
    sleep 0.5
done
# Not while a restore is being switched in: in the middle of it the database has another
# name for a moment, and an empty one made here would be in its way.
if [ ! -e "$DATA_DIR/restore/state" ] && [ "$(psql -h "$RUN_DIR" -U remvanta -d postgres -Atc "SELECT 1 FROM pg_database WHERE datname='remvanta'")" != "1" ]; then
    createdb -h "$RUN_DIR" -U remvanta remvanta
fi

# ---- a restore staged with "remvanta restore" is applied here, before anything reads the data
# A restore that was interrupted while it replaced the data is finished here too; one the
# server never started on is undone. While restore/state still exists after a failure the
# database and the keys may not belong together, so nothing is started.
if [ -d "$DATA_DIR/restore/pending" ] || [ -e "$DATA_DIR/restore/state" ]; then
    if ! remvanta restore-apply; then
        if [ -e "$DATA_DIR/restore/state" ]; then
            echo "remvanta: the restore is unfinished. Not starting. Restart the container to try again." >&2
            stop_all
            exit 1
        fi
        echo "remvanta: starting with the data as it was before the restore" >&2
    fi
fi

# ---- coturn (relay for sessions that cannot connect directly)
# The relay accepts only short-lived credentials derived from this secret. It is created
# here on first start; nobody has to supply it.
if [ ! -s "$SECRETS_DIR/turn.secret" ]; then
    head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' >"$SECRETS_DIR/turn.secret"
fi
# The relay over TLS (port 5349) is on when a certificate and its key are there. Some networks
# let nothing out but TLS; a session from such a place can only be relayed this way.
TLS_CERT=${REMVANTA_RELAY_TLS_CERT:-/certs/fullchain.pem}
TLS_KEY=${REMVANTA_RELAY_TLS_KEY:-/certs/privkey.pem}
relay_tls=""
if [ -e "$TLS_CERT" ] || [ -e "$TLS_KEY" ]; then
    if ! [ -r "$TLS_CERT" ] || ! [ -r "$TLS_KEY" ]; then
        echo "remvanta: the relay's certificate ($TLS_CERT) and key ($TLS_KEY) must both be there and readable by user $(id -u):$(id -g)." >&2
        stop_all
        exit 1
    fi
    relay_tls=1
    touch "$RUN_DIR/tls.stamp"
    echo "remvanta: the relay also listens with TLS on port 5349"
fi
{
    echo "listening-port=3478"
    echo "min-port=$RELAY_MIN"
    echo "max-port=$RELAY_MAX"
    echo "use-auth-secret"
    echo "static-auth-secret=$(cat "$SECRETS_DIR/turn.secret")"
    echo "realm=remvanta"
    echo "fingerprint"
    echo "no-cli"
    if [ -n "$relay_tls" ]; then
        echo "tls-listening-port=5349"
        echo "cert=$TLS_CERT"
        echo "pkey=$TLS_KEY"
        echo "no-tlsv1"
        echo "no-tlsv1_1"
    else
        echo "no-tls"
    fi
    echo "no-dtls"
    echo "no-multicast-peers"
    echo "no-software-attribute"
    echo "stale-nonce=600"
    echo "userdb=$RUN_DIR/turndb"
    echo "pidfile=$RUN_DIR/turnserver.pid"
    echo "log-file=stdout"
    echo "simple-log"
    # The relay must never be a way to reach the container itself or cloud metadata.
    echo "denied-peer-ip=127.0.0.0-127.255.255.255"
    echo "denied-peer-ip=169.254.0.0-169.254.255.255"
    echo "denied-peer-ip=::1"
    echo "denied-peer-ip=fe80::-febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff"
    if [ -n "${REMVANTA_EXTERNAL_IP:-}" ]; then
        echo "external-ip=$REMVANTA_EXTERNAL_IP"
    fi
} >"$RUN_DIR/turnserver.conf"
turnserver -c "$RUN_DIR/turnserver.conf" &
turn_pid=$!

# ---- guacd (speaks RDP and VNC for the server)
# It listens inside the container only: the server is its one client, and the server decides
# who may connect to what. Its home folder is where FreeRDP keeps its own files.
mkdir -p "$RUN_DIR/guacd"
HOME="$RUN_DIR/guacd" guacd -f -b 127.0.0.1 -l 4822 -L info &
guacd_pid=$!

# ---- the server
REMVANTA_ADMIN_USERNAME="$admin_username" REMVANTA_ADMIN_PASSWORD="$admin_password" REMVANTA_RELAY_TLS="$relay_tls" remvanta serve &
app_pid=$!
unset admin_username admin_password

# Wait until one of the four stops, then stop the rest.
while kill -0 "$pg_pid" 2>/dev/null && kill -0 "$turn_pid" 2>/dev/null && kill -0 "$guacd_pid" 2>/dev/null && kill -0 "$app_pid" 2>/dev/null; do
    sleep 2 &
    wait $! || true
    # A renewed certificate: the relay reads it again without stopping.
    if [ -n "$relay_tls" ] && { [ "$TLS_CERT" -nt "$RUN_DIR/tls.stamp" ] || [ "$TLS_KEY" -nt "$RUN_DIR/tls.stamp" ]; }; then
        touch "$RUN_DIR/tls.stamp"
        kill -USR2 "$turn_pid" 2>/dev/null || true
        echo "remvanta: the relay's certificate changed and was read again"
    fi
done
echo "remvanta: a part of the server stopped; shutting down so the container restarts as a whole" >&2
stop_all
exit 1
