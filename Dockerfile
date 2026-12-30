# Remvanta: one image with the server, its PostgreSQL 17 database and the coturn relay.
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
# The newest app of each system: "windows=0.17.1 macos=0.17.0 linux=0.17.0".
ARG APP_VERSIONS=
RUN CGO_ENABLED=0 go build -trimpath \
      -ldflags "-s -w -X github.com/Fahed-Alhammadi/Remvanta/server/internal/api.Version=${VERSION} -X 'github.com/Fahed-Alhammadi/Remvanta/server/internal/api.AppVersions=${APP_VERSIONS}'" \
      -o /out/remvanta ./cmd/remvanta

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
 && rm -rf /var/lib/apt/lists/* /usr/lib/postgresql/17/lib/llvmjit* \
      /usr/lib/*-linux-gnu/libLLVM*.so* /usr/lib/*-linux-gnu/libz3.so*

COPY --from=build /out/remvanta /usr/local/bin/remvanta
COPY docker/entrypoint.sh /usr/local/bin/remvanta-entrypoint
COPY docker/run.sh /usr/local/bin/remvanta-run
RUN chmod 755 /usr/local/bin/remvanta-entrypoint /usr/local/bin/remvanta-run \
 && mkdir -p /data /run/remvanta && chown 1000:1000 /data /run/remvanta && chmod 700 /data /run/remvanta

# Internal defaults. A user sets none of these.
ENV REMVANTA_DATA_DIR=/data \
    REMVANTA_RUN_DIR=/run/remvanta \
    REMVANTA_LISTEN=:8080 \
    REMVANTA_DATABASE_URL="host=/run/remvanta user=remvanta dbname=remvanta" \
    PATH=/usr/lib/postgresql/17/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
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
