# The tools with which scripts/e2e-tunnel.sh makes a line slow or cuts it. Not shipped.
FROM alpine:3.25.1
RUN apk add --no-cache nftables python3
