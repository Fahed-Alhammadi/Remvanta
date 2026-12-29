# 0002: One container, two short files

Date: 2026-12-18. Status: accepted by the owner.

## Decision

The server ships as a single container image that holds:

- the Go server, which also serves the web console's static files,
- PostgreSQL 17, listening only inside the container,
- coturn, for STUN and the relay.

A user edits two short files, `docker-compose.yaml` and `.env`.

## What changes from the kit

| Kit | Remvanta |
|---|---|
| Four services: `api`, `web`, `db`, `turn` | One service |
| Nginx serves the console | The Go binary serves it |
| Secrets supplied as files the operator creates | Signing key, database password and relay secret are generated on first start, mode 0600. `_FILE` forms exist for Docker secrets |
| Owner created by a one-time local command | `REMVANTA_ADMIN_USERNAME` and `REMVANTA_ADMIN_PASSWORD` in `.env`; the owner must set up MFA at first sign-in |
| `${VAR}` interpolation in Compose | Values written directly, `env_file: .env` |
| Fixed container user 10001 | `PUID` and `PGID`, applied by the entrypoint |
| TURN on host networking, 100 relay ports | Published ports, 20 relay ports by default (49160 to 49179) |

## Ports

| Port | Protocol | Purpose |
|---|---|---|
| 8080 | TCP | Console, API, signaling. A reverse proxy adds HTTPS |
| 3478 | UDP and TCP | STUN and TURN |
| 5349 | TCP | TURN over TLS, optional (on when a certificate is in `/certs`) |
| 49160 to 49179 | UDP | Relayed sessions, one or two ports each |

Changed 2026-12-26 ([0021](0021-one-server-one-page.md)): a deployment used only on a LAN needs 3478 too. A browser hides its address there,
and without 3478 some connections find no path. Until then this said that the first row was enough.

Changed 2026-12-29 ([0024](0024-sessions-through-the-server.md)): the first row is enough again, for computers with 0.14.0 or newer. The others are off in the example.

## Costs accepted

- The relay cannot be moved to another machine without a second deployment mode. A relay-only mode of the same
  image is planned for hosts that have no public address.
- A relay under load shares a container with the database.
- Three processes in one container need a small supervisor in the entrypoint.

## Kept from the kit

No privileged container, all capabilities dropped except those needed to switch user, `no-new-privileges`, no
Docker socket, health check, pinned base images, the relay's denied private address ranges, short-lived relay
credentials.
