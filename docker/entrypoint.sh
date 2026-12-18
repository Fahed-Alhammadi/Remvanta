#!/bin/sh
# Starts Remvanta as PUID:PGID (default 1000:1000), so the files it writes belong to that user
# on the host, never to root.
#
# Started as root (the default): read secrets from files, give Remvanta's own folders to
# PUID:PGID, then drop to that user with no capabilities left. This needs the CHOWN, SETUID
# and SETGID capabilities for this step only. Started as another user (compose `user:`): run
# directly and change nothing.
set -eu

# REMVANTA_ADMIN_USERNAME_FILE and REMVANTA_ADMIN_PASSWORD_FILE (Docker and Compose secrets):
# read the file here, while still root, so a secret only root can read works after the switch.
cr=$(printf '\r')
for name in REMVANTA_ADMIN_USERNAME REMVANTA_ADMIN_PASSWORD; do
    eval "file=\${${name}_FILE:-}"
    [ -n "$file" ] || continue
    eval "value=\${${name}:-}"
    if [ -n "$value" ]; then
        echo "remvanta: set either $name or ${name}_FILE, not both" >&2
        exit 64
    fi
    if ! value=$(cat -- "$file" 2>/dev/null); then
        # Root has no capability to read another user's private file: try as PUID:PGID.
        if [ "$(id -u)" != "0" ] ||
            ! value=$(setpriv --reuid="${PUID:-1000}" --regid="${PGID:-1000}" --clear-groups cat -- "$file" 2>/dev/null); then
            echo "remvanta: ${name}_FILE: cannot read $file (it must be readable by root or by PUID:PGID)" >&2
            exit 1
        fi
    fi
    value=${value%"$cr"}
    if [ -z "$value" ]; then
        echo "remvanta: ${name}_FILE: $file is empty" >&2
        exit 64
    fi
    export "$name=$value"
done
unset cr file value name REMVANTA_ADMIN_USERNAME_FILE REMVANTA_ADMIN_PASSWORD_FILE

DATA_DIR="${REMVANTA_DATA_DIR:-/data}"
RUN_DIR="${REMVANTA_RUN_DIR:-/run/remvanta}"

if [ "$(id -u)" != "0" ]; then
    exec tini -- "$@"
fi

PUID="${PUID:-1000}"
PGID="${PGID:-1000}"
case "$PUID" in '' | *[!0-9]*) echo "remvanta: PUID must be a number (got '$PUID')" >&2; exit 64 ;; esac
case "$PGID" in '' | *[!0-9]*) echo "remvanta: PGID must be a number (got '$PGID')" >&2; exit 64 ;; esac
if [ "$PUID" = "0" ]; then
    echo "remvanta: PUID=0 is not supported: PostgreSQL refuses to run as root. Use a normal user id." >&2
    exit 64
fi

# Effective capabilities of this shell: CHOWN is bit 0, SETGID bit 6, SETUID bit 7.
caps=$(sed -n 's/^CapEff:[[:space:]]*//p' "/proc/$$/status")
if [ $((0x${caps:-0} & 0xC1)) -ne $((0xC1)) ]; then
    echo "remvanta: cannot switch to PUID=$PUID PGID=$PGID: the container lacks the CHOWN, SETUID or SETGID" \
        "capability. Add 'cap_add: [CHOWN, SETUID, SETGID]' next to 'cap_drop: [ALL]'." >&2
    exit 1
fi

# Give Remvanta's own folders to PUID:PGID. A folder that already belongs to that user was
# written by Remvanta itself and is left alone, which keeps later starts fast.
# The folders are private (mode 700), and root has no capability here to read another user's
# private folder. So: take each folder for root on the way down (find acts on a folder before
# it opens it), then hand everything to PUID:PGID on the way back up. -h changes a symlink,
# never its target.
for dir in "$DATA_DIR" "$RUN_DIR"; do
    [ "$(stat -c '%u:%g' "$dir")" = "$PUID:$PGID" ] && continue
    if ! find "$dir" -xdev -exec chown -h 0:0 {} \; ||
        ! find "$dir" -xdev -depth -exec chown -h "$PUID:$PGID" {} +; then
        echo "remvanta: cannot give $dir to $PUID:$PGID; check the volume's permissions" >&2
        exit 1
    fi
done

# PostgreSQL looks up the name of the user it runs as, so that user needs a passwd entry.
if ! getent passwd "$PUID" >/dev/null; then
    getent group "$PGID" >/dev/null || echo "remvanta:x:$PGID:" >>/etc/group
    echo "remvanta:x:$PUID:$PGID:Remvanta:$DATA_DIR:/usr/sbin/nologin" >>/etc/passwd
fi

# tini becomes process 1 (it reaps children and passes signals on), already as PUID:PGID.
# Changing user drops every capability; no-new-privileges keeps it that way.
exec setpriv --reuid="$PUID" --regid="$PGID" --clear-groups --inh-caps=-all -- tini -- "$@"
