# A throwaway computer with Remote Desktop turned on (xrdp), for scripts/e2e-gateway.sh.
# It is a test target only and is never published. The account's password comes from
# TEST_PASSWORD when the container starts.
FROM debian:trixie-slim
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        xrdp xorgxrdp xserver-xorg-core xterm xclip x11-xserver-utils fonts-dejavu-core dbus-x11 ssl-cert python3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -s /bin/bash tester && adduser xrdp ssl-cert \
    && mkdir -p /srv/proof && chown tester /srv/proof
COPY session.sh /etc/xrdp/startwm.sh
COPY loop.sh /usr/local/bin/remvanta-test-loop
RUN chmod 755 /etc/xrdp/startwm.sh /usr/local/bin/remvanta-test-loop
EXPOSE 3389 8000
CMD ["sh", "-c", ": \"${TEST_PASSWORD:?}\"; echo \"tester:$TEST_PASSWORD\" | chpasswd; rm -f /var/run/xrdp/*.pid; (cd /srv/proof && python3 -m http.server 8000 >/dev/null 2>&1 &); xrdp-sesman && exec xrdp --nodaemon"]
