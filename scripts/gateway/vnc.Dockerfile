# A throwaway computer with a VNC server (TigerVNC), for scripts/e2e-gateway.sh.
# It is a test target only and is never published. The VNC password comes from
# TEST_PASSWORD when the container starts (VNC uses its first eight characters).
FROM debian:trixie-slim
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        tigervnc-standalone-server tigervnc-tools xterm xclip x11-xserver-utils fonts-dejavu-core python3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -s /bin/bash tester \
    && mkdir -p /srv/proof && chown tester /srv/proof
COPY session.sh /usr/local/bin/remvanta-test-session
COPY loop.sh /usr/local/bin/remvanta-test-loop
RUN chmod 755 /usr/local/bin/remvanta-test-session /usr/local/bin/remvanta-test-loop
USER tester
WORKDIR /home/tester
EXPOSE 5900 8000
CMD ["sh", "-c", ": \"${TEST_PASSWORD:?}\"; printf '%s\\n' \"$TEST_PASSWORD\" | tigervncpasswd -f > .vncpw && chmod 600 .vncpw; (cd /srv/proof && python3 -m http.server 8000 >/dev/null 2>&1 &); Xtigervnc :1 -geometry 1280x720 -depth 24 -rfbport 5900 -localhost=0 -SecurityTypes VncAuth -PasswordFile .vncpw & sleep 1; DISPLAY=:1 exec remvanta-test-session"]
