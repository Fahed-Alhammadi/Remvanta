# Remvanta: one image with the server, its PostgreSQL 17 database, the coturn relay and
# Guacamole's guacd (which speaks RDP and VNC for the server).
# The entrypoint prepares as root, then everything runs as PUID:PGID with no capabilities.

# The web console is built first and then compiled into the server binary.
FROM node:26.15.1-trixie-slim AS console
WORKDIR /src/apps/console
RUN npm install -g pnpm@12.30.1
COPY apps/console/package.json apps/console/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY apps/console/ ./
RUN pnpm exec tsc --noEmit && pnpm exec vite build

FROM golang:1.27.5-trixie AS build
WORKDIR /src/server
COPY server/go.mod server/go.sum ./
RUN go mod download
COPY server/ ./
COPY --from=console /src/apps/console/dist/ ./internal/console/web/
# Given by the release; a build by hand is "dev".
ARG VERSION=dev
RUN CGO_ENABLED=0 go build -trimpath \
      -ldflags "-s -w -X github.com/Fahed-Alhammadi/Remvanta/server/internal/api.Version=${VERSION}" \
      -o /out/remvanta ./cmd/remvanta

# guacd, the part of Apache Guacamole that speaks RDP and VNC. Debian has no package for it,
# so it is compiled here from the Apache source release. FreeRDP and LibVNCClient come from
# Debian. Not built: SSH, Telnet, Kubernetes, recording tools, sound.
FROM debian:trixie-slim AS guacd
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      build-essential pkg-config ca-certificates curl libcairo2-dev libjpeg62-turbo-dev libpng-dev libwebp-dev \
      uuid-dev freerdp3-dev libvncserver-dev libssl-dev \
 && rm -rf /var/lib/apt/lists/*
ARG GUACD_VERSION=1.6.0
ARG GUACD_SHA256=8bc45675da96d7b6f39728160181e3d4ff3c08f460f6d26de5805b642bf13f2b
RUN curl -fsSL -o /tmp/guacd.tar.gz "https://downloads.apache.org/guacamole/${GUACD_VERSION}/source/guacamole-server-${GUACD_VERSION}.tar.gz" \
 && echo "${GUACD_SHA256}  /tmp/guacd.tar.gz" | sha256sum -c - \
 && mkdir /src && tar -xzf /tmp/guacd.tar.gz -C /src --strip-components=1 && rm /tmp/guacd.tar.gz
WORKDIR /src
# FreeRDP 3.6 marks a function that guacd 1.6.0 still calls as deprecated, and guacd builds
# with warnings as errors: that one warning is let through.
RUN ./configure --prefix=/opt/guacd --disable-guacenc --disable-guaclog --disable-static \
      --without-pulse --without-ssh --without-telnet --without-kubernetes --without-terminal \
      CFLAGS="-O2 -Wno-error=deprecated-declarations" >/tmp/configure.log 2>&1 || { tail -50 /tmp/configure.log; exit 1; } \
 && make -j"$(nproc)" >/tmp/make.log 2>&1 || { tail -50 /tmp/make.log; exit 1; } \
 && make install >/dev/null \
 && test -e /opt/guacd/lib/libguac-client-rdp.so && test -e /opt/guacd/lib/libguac-client-vnc.so \
 && rm -f /opt/guacd/lib/*.la && strip /opt/guacd/sbin/guacd /opt/guacd/lib/*.so.*.*.*

FROM debian:trixie-slim
LABEL org.opencontainers.image.title="Remvanta" \
      org.opencontainers.image.description="Self-hosted, consent-based remote desktop server" \
      org.opencontainers.image.licenses="MIT"

# PostgreSQL 17 and coturn from Debian, so they get Debian's security updates. No default
# database cluster: the container creates its own under /data. The optional LLVM JIT is
# removed (PostgreSQL runs with jit=off).
RUN mkdir -p /etc/postgresql-common/createcluster.d \
 && echo "create_main_cluster = false" > /etc/postgresql-common/createcluster.d/remvanta.conf \
 && apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      postgresql-17 coturn tini ca-certificates \
      libfreerdp-client3-3 libvncclient1 libcairo2 libjpeg62-turbo libpng16-16t64 libwebp7 libuuid1 \
 && rm -rf /var/lib/apt/lists/* /usr/lib/postgresql/17/lib/llvmjit* \
      /usr/lib/*-linux-gnu/libLLVM*.so* /usr/lib/*-linux-gnu/libz3.so*

COPY --from=build /out/remvanta /usr/local/bin/remvanta
COPY --from=guacd /opt/guacd /opt/guacd
RUN echo /opt/guacd/lib >/etc/ld.so.conf.d/guacd.conf && ldconfig
COPY docker/entrypoint.sh /usr/local/bin/remvanta-entrypoint
COPY docker/run.sh /usr/local/bin/remvanta-run
RUN chmod 755 /usr/local/bin/remvanta-entrypoint /usr/local/bin/remvanta-run \
 && mkdir -p /data /run/remvanta && chown 1000:1000 /data /run/remvanta && chmod 700 /data /run/remvanta

# Internal defaults. A user sets none of these.
ENV REMVANTA_DATA_DIR=/data \
    REMVANTA_RUN_DIR=/run/remvanta \
    REMVANTA_LISTEN=:8080 \
    REMVANTA_DATABASE_URL="host=/run/remvanta user=remvanta dbname=remvanta" \
    REMVANTA_GUACD=127.0.0.1:4822 \
    PATH=/opt/guacd/sbin:/usr/lib/postgresql/17/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    LC_ALL=C.UTF-8

VOLUME ["/data"]
EXPOSE 8080/tcp 3478/tcp 3478/udp 5349/tcp 49160-49179/udp
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s CMD ["remvanta", "healthcheck"]
# Last, so that a new number does not build anything again.
ARG VERSION=dev
LABEL org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.source="https://github.com/Fahed-Alhammadi/Remvanta"
ENTRYPOINT ["remvanta-entrypoint"]
CMD ["remvanta-run"]
