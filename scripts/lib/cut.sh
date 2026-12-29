#!/bin/sh
# Cuts a network of a container and mends it again, as a test asks for it. It runs in a container
# of scripts/lib/line.Dockerfile that shares the other one's network. Used by scripts/e2e-tunnel.sh.
#
#   sh cut.sh FILE ADDRESS
#
# ADDRESS is that container's own in the network that is meant. FILE says how it is now:
#   open   everything passes
#   cut    nothing passes, and nobody is told
#   reset  every connection is closed, and no new one can be made
# FILE.now repeats it once it is so.
set -eu
file=$1
dev=$(ip -o -4 addr | awk -v at="$2/" 'index($4, at) == 1 { print $2 }')
[ -n "$dev" ] || { echo "no network with $2 here" >&2; exit 1; }
table="cut_$(basename "$file" | tr -c 'a-z\n' _)"
now=
while :; do
    out=
    want=$(cat "$file" 2>/dev/null || true)
    if [ -n "$want" ] && [ "$want" != "$now" ]; then
        case $want in
            open) rule= ;;
            cut) rule=drop ;;
            # The words that close a connection pass, or the other end would only see silence.
            reset) rule='meta l4proto tcp reject with tcp reset' out='tcp flags rst accept' ;;
            *) echo "what is '$want'?" >&2; exit 1 ;;
        esac
        nft -f - <<RULES
table inet $table
delete table inet $table
table inet $table {
    chain into {
        type filter hook input priority -10;
        ${rule:+iifname "$dev" $rule}
    }
    chain out {
        type filter hook output priority -10;
        $out
        ${rule:+oifname "$dev" $rule}
    }
}
RULES
        now=$want
        echo "$want" >"$file.now"
    fi
    sleep 0.05
done
